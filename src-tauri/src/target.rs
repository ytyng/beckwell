// 接続先 (ローカル / SSH / Kubernetes) の設定と、接続先ごとのコマンドの組み立て
use portable_pty::CommandBuilder;
use serde::{Deserialize, Serialize};
use std::process::Command;

pub const LOCAL_TARGET: &str = "local";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TargetConfig {
    pub name: String,
    // ssh に渡す接続先 (~/.ssh/config の Host、または user@host)
    pub ssh: Option<String>,
    pub kubernetes: Option<KubernetesConfig>,
    pub working_directory: Option<String>,
    // その接続先で使えるエージェント (claude / codex)。省略時は両方。入っていないものは新規タブの画面で選べない
    pub agents: Option<Vec<Agent>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct KubernetesConfig {
    pub kubeconfig: Option<String>,
    pub context: Option<String>,
    pub namespace: Option<String>,
    // pod は `kubectl exec deploy/<名前>` に選ばせる
    pub deployment: String,
    pub container: Option<String>,
}

#[derive(Debug, Clone)]
pub enum Connection {
    Local,
    Ssh(String),
    Kubernetes(KubernetesConfig),
}

#[derive(Debug, Clone)]
pub struct Target {
    pub name: String,
    pub connection: Connection,
    pub working_directory: Option<String>,
    // この接続先で使えるエージェント (Shell は含めない。Shell は常に開ける)
    pub agents: Vec<Agent>,
}

impl Target {
    pub fn local(working_directory: Option<String>) -> Self {
        Target {
            name: LOCAL_TARGET.to_string(),
            connection: Connection::Local,
            working_directory,
            agents: ALL_AGENTS.to_vec(),
        }
    }

    // この接続先でそのエージェントを起動してよいか。素のシェルは常に開ける
    pub fn check_agent(&self, agent: Agent) -> Result<(), String> {
        if agent == Agent::Shell || self.agents.contains(&agent) {
            Ok(())
        } else {
            Err(format!("{:?} is not available on the target \"{}\"", agent, self.name))
        }
    }

    pub fn is_local(&self) -> bool {
        matches!(self.connection, Connection::Local)
    }

    pub fn kind(&self) -> &'static str {
        match self.connection {
            Connection::Local => "local",
            Connection::Ssh(_) => "ssh",
            Connection::Kubernetes(_) => "kubernetes",
        }
    }
}

// タブで起動するもの。shell はターミナルタブ専用 (素のシェル)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Agent {
    Claude,
    Codex,
    Shell,
}

// 接続先の agents を省略した時に使えるエージェント
const ALL_AGENTS: [Agent; 2] = [Agent::Claude, Agent::Codex];

impl Agent {
    fn command(self) -> Option<&'static str> {
        match self {
            Agent::Claude => Some("claude"),
            Agent::Codex => Some("codex"),
            Agent::Shell => None,
        }
    }
}

// `-` で始まる値をコマンドの引数に置くと、ssh / kubectl のオプションとして解釈される
// (例: ssh の `-oProxyCommand=...` は任意のコマンドを実行できる)
fn reject_option_like(label: &str, value: &str) -> Result<(), String> {
    if value.trim().is_empty() {
        return Err(format!("{} is empty", label));
    }
    if value.starts_with('-') {
        return Err(format!("{} must not start with '-': {}", label, value));
    }
    Ok(())
}

pub fn build_targets(configs: &[TargetConfig]) -> Result<Vec<Target>, String> {
    let mut targets: Vec<Target> = Vec::new();
    for config in configs {
        let name = config.name.trim();
        if name.is_empty() {
            return Err("targets: name is empty".to_string());
        }
        if name == LOCAL_TARGET {
            return Err(format!("targets: the name \"{}\" is reserved", LOCAL_TARGET));
        }
        if targets.iter().any(|t| t.name == name) {
            return Err(format!("targets: duplicate name \"{}\"", name));
        }

        let connection = match (&config.ssh, &config.kubernetes) {
            (Some(destination), None) => {
                reject_option_like(&format!("targets.{}.ssh", name), destination)?;
                Connection::Ssh(destination.clone())
            }
            (None, Some(kubernetes)) => {
                let prefix = format!("targets.{}.kubernetes", name);
                reject_option_like(&format!("{}.deployment", prefix), &kubernetes.deployment)?;
                for (key, value) in [
                    ("kubeconfig", &kubernetes.kubeconfig),
                    ("context", &kubernetes.context),
                    ("namespace", &kubernetes.namespace),
                    ("container", &kubernetes.container),
                ] {
                    if let Some(value) = value {
                        reject_option_like(&format!("{}.{}", prefix, key), value)?;
                    }
                }
                Connection::Kubernetes(kubernetes.clone())
            }
            _ => {
                return Err(format!(
                    "targets.{}: specify exactly one of \"ssh\" or \"kubernetes\"",
                    name
                ));
            }
        };

        let agents = match &config.agents {
            None => ALL_AGENTS.to_vec(),
            Some(agents) => {
                if agents.is_empty() || agents.contains(&Agent::Shell) {
                    return Err(format!(
                        "targets.{}.agents: list one or both of \"claude\" and \"codex\"",
                        name
                    ));
                }
                agents.clone()
            }
        };

        targets.push(Target {
            name: name.to_string(),
            connection,
            working_directory: config.working_directory.clone().filter(|d| !d.trim().is_empty()),
            agents,
        });
    }
    Ok(targets)
}

pub fn expand_home(path: &str) -> String {
    if path == "~" || path.starts_with("~/") {
        if let Some(home) = dirs::home_dir() {
            return format!("{}{}", home.to_string_lossy(), &path[1..]);
        }
    }
    path.to_string()
}

fn sh_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

// sh の `cd --` に渡す引数。`~` は引用符の中では展開されないので $HOME に置き換える
fn cd_argument(directory: &str) -> String {
    if directory == "~" {
        "\"$HOME\"".to_string()
    } else if let Some(rest) = directory.strip_prefix("~/") {
        format!("\"$HOME\"/{}", sh_quote(rest))
    } else {
        sh_quote(directory)
    }
}

// 接続先の側で使うログインシェル。コンテナでは SHELL が無いことがあり、その時は bash があれば bash、無ければ sh。
// concat! に渡すのでマクロにしてある
macro_rules! login_shell {
    () => {
        "${SHELL:-$(command -v bash || echo /bin/sh)}"
    };
}

// 接続先の側で argv を起動する sh スクリプト。
// PATH を .zshrc などの対話シェル用の rc ファイルでしか通していない環境があるので、対話ログインシェル (-lic) を経由する。
// rc ファイルが出力するもの (バナーや「no job control」の警告) が JSON 行の中継に混ざらないよう、
// rc の実行中は標準出力と標準エラーを捨て、コマンドを exec する時に fd 3 / 4 から元へ戻す。
// ただし bash 3.2 (macOS の /bin/bash) は対話ログインシェルの起動時に fd 3 以降を閉じるので、
// 先に fd 3 へ書けるかを試し、書けなければ非対話のログインシェル (-lc) にする
fn remote_script(working_directory: Option<&str>, argv: &[String]) -> String {
    let mut script = String::new();
    if let Some(directory) = working_directory {
        script.push_str(&format!("cd -- {} || exit 1\n", cd_argument(directory)));
    }
    script.push_str(concat!(
        "exec 3>&1 4>&2 1>/dev/null 2>/dev/null\n",
        "s=\"", login_shell!(), "\"\n",
        "if \"$s\" -lic ': >&3' </dev/null; then f=-lic\n",
        "elif \"$s\" -lc ': >&3' </dev/null; then f=-lc\n",
        "else echo \"cli-agent-chat: the login shell $s cannot start the command\" >&4; exit 1\n",
        "fi\n",
        "exec \"$s\" \"$f\" 'exec \"$@\" 1>&3 2>&4 3>&- 4>&-' sh",
    ));
    for arg in argv {
        script.push(' ');
        script.push_str(&sh_quote(arg));
    }
    script
}

// 手元で起動するプログラムと引数 (ssh / kubectl)。ローカルの接続先では None
fn connector(target: &Target, tty: bool, remote_command: &[String]) -> Option<Vec<String>> {
    match &target.connection {
        Connection::Local => None,
        Connection::Ssh(destination) => {
            let mut args = vec!["ssh".to_string()];
            if tty {
                args.push("-t".into());
            } else {
                // パイプで繋ぐ時はパスワードなどを尋ねられても答えられないので、尋ねずに失敗させる
                args.extend(["-T".into(), "-o".into(), "BatchMode=yes".into()]);
            }
            args.extend(["--".into(), destination.clone()]);
            // ssh は残りの引数を空白で連結して相手のログインシェルに渡すので、1 つの文字列にまとめて引用する
            let joined: Vec<String> = remote_command.iter().map(|a| sh_quote(a)).collect();
            args.push(joined.join(" "));
            Some(args)
        }
        Connection::Kubernetes(kubernetes) => {
            let mut args = vec!["kubectl".to_string()];
            if let Some(kubeconfig) = &kubernetes.kubeconfig {
                args.extend(["--kubeconfig".into(), expand_home(kubeconfig)]);
            }
            if let Some(context) = &kubernetes.context {
                args.extend(["--context".into(), context.clone()]);
            }
            if let Some(namespace) = &kubernetes.namespace {
                args.extend(["--namespace".into(), namespace.clone()]);
            }
            args.extend(["exec".into(), if tty { "-it" } else { "-i" }.into()]);
            args.push(format!("deploy/{}", kubernetes.deployment));
            if let Some(container) = &kubernetes.container {
                args.extend(["--container".into(), container.clone()]);
            }
            args.push("--".into());
            args.extend(remote_command.iter().cloned());
            Some(args)
        }
    }
}

fn local_shell() -> String {
    std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".to_string())
}

// stdin / stdout をパイプで繋いで argv を起動するコマンド (チャットタブ用)。
// GUI アプリはシェルの PATH を引き継がないので、手元で起動するもの (claude / ssh / kubectl) は
// ログインシェル経由で探させる。exec で置き換えるので、子プロセスの PID は起動したプログラム自身を指す
pub fn pipe_command(target: &Target, working_directory: Option<&str>, argv: &[String]) -> Command {
    let mut command = Command::new(local_shell());
    command.arg("-lc").arg("exec \"$@\"").arg("sh");
    let remote_command = vec![
        "sh".to_string(),
        "-c".to_string(),
        remote_script(working_directory, argv),
    ];
    match connector(target, false, &remote_command) {
        Some(args) => {
            command.args(args);
        }
        None => {
            command.args(argv);
            if let Some(directory) = working_directory {
                command.current_dir(directory);
            }
        }
    }
    command
}

// 接続先の側でターミナル用のシェルを開く sh スクリプト。作業ディレクトリへ移動し、エージェントを選んでいれば
// 対話ログインシェル経由で実行し、それが終わったらログインシェルに移る。
// シェルが開いてからコマンドを打ち込む方法は取らない。ssh がパスワードやホスト鍵の確認を尋ねた時、
// 先に送った入力がその応答として読まれてしまう
fn remote_pty_script(working_directory: Option<&str>, agent: Agent) -> String {
    let mut script = String::new();
    if let Some(directory) = working_directory {
        script.push_str(&format!("cd -- {} || exit 1\n", cd_argument(directory)));
    }
    script.push_str(concat!("s=\"", login_shell!(), "\"\n"));
    if let Some(command) = agent.command() {
        script.push_str(&format!("\"$s\" -lic {}\n", sh_quote(command)));
    }
    script.push_str("exec \"$s\" -l");
    script
}

// PTY で起動するシェル (ターミナルタブ用)
pub fn pty_command(target: &Target, agent: Agent) -> CommandBuilder {
    let mut command = CommandBuilder::new(local_shell());
    let remote_command = vec![
        "sh".to_string(),
        "-c".to_string(),
        remote_pty_script(target.working_directory.as_deref(), agent),
    ];
    match connector(target, true, &remote_command) {
        Some(args) => {
            command.args(["-lc", "exec \"$@\"", "sh"]);
            command.args(args);
        }
        None => {
            command.args(["-l", "-i"]);
        }
    }
    command
}

// ローカルのシェルが開いた後に、最初の入力として送るコマンド行。
// startupCommand は素のシェル用で、エージェントを選んだ時はそのコマンドだけを実行する。
// リモートでは pty_command が起動時のコマンドとして渡すので、何も送らない
pub fn pty_initial_input(target: &Target, agent: Agent, startup_command: Option<&str>) -> Option<String> {
    if !target.is_local() {
        return None;
    }
    match agent.command() {
        Some(command) => Some(command.to_string()),
        None => startup_command.map(|c| c.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ssh_config(name: &str, destination: &str) -> TargetConfig {
        TargetConfig {
            name: name.to_string(),
            ssh: Some(destination.to_string()),
            kubernetes: None,
            working_directory: None,
            agents: None,
        }
    }

    fn kubernetes_target() -> Target {
        Target {
            name: "york".to_string(),
            connection: Connection::Kubernetes(KubernetesConfig {
                kubeconfig: Some("/k/config".to_string()),
                context: Some("ctx".to_string()),
                namespace: Some("ns".to_string()),
                deployment: "dep".to_string(),
                container: Some("main".to_string()),
            }),
            working_directory: Some("/workspace".to_string()),
            agents: ALL_AGENTS.to_vec(),
        }
    }

    fn strings(values: &[&str]) -> Vec<String> {
        values.iter().map(|v| v.to_string()).collect()
    }

    // sh が実際に解釈した結果で確かめる (引用の規則を手で書き写して比べない)
    fn sh_eval(script: &str) -> String {
        let output = Command::new("sh").arg("-c").arg(script).output().unwrap();
        String::from_utf8(output.stdout).unwrap()
    }

    #[test]
    fn sh_quote_round_trips_through_sh() {
        // Arrange
        let value = "it's a \"test\" $HOME `id` \\ ; | &\nnext";

        // Act
        let printed = sh_eval(&format!("printf %s {}", sh_quote(value)));

        // Assert
        assert_eq!(printed, value);
    }

    #[test]
    fn cd_argument_expands_home_but_not_other_characters() {
        // Arrange
        let home = "/tmp/home dir";
        let script = |directory: &str| {
            format!("HOME={}; printf %s {}", sh_quote(home), cd_argument(directory))
        };

        // Act / Assert
        assert_eq!(sh_eval(&script("~")), home);
        assert_eq!(sh_eval(&script("~/work $x")), format!("{}/work $x", home));
        assert_eq!(sh_eval(&script("/abs/~/dir")), "/abs/~/dir");
        assert_eq!(sh_eval(&script("~user")), "~user");
    }

    #[test]
    fn remote_script_runs_argv_and_hides_rc_output() {
        // Arrange: rc ファイルの代わりに、標準出力と標準エラーへ書いてから argv を exec する偽のシェルを使う
        let dir = std::env::temp_dir().join(format!("cli-agent-chat-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // macOS の一時ディレクトリはシンボリックリンクの先にあるので、pwd -P と比べられる形にしておく
        let dir = std::fs::canonicalize(&dir).unwrap();
        let fake_shell = dir.join("fake-shell");
        std::fs::write(
            &fake_shell,
            "#!/bin/sh\necho rc-stdout\necho rc-stderr >&2\n[ \"$1\" = -lic ] || exit 9\nshift\nexec sh -c \"$@\"\n",
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&fake_shell, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let argv = strings(&["sh", "-c", "pwd -P; printf '%s|' \"$@\"; echo err >&2", "sh", "a b", "c'd"]);
        let script = remote_script(Some(dir.to_str().unwrap()), &argv);

        // Act
        let output = Command::new("sh")
            .arg("-c")
            .arg(&script)
            .env("SHELL", &fake_shell)
            .output()
            .unwrap();

        // Assert: argv はそのまま届き、作業ディレクトリで動き、rc の出力はどちらにも出ない
        let stdout = String::from_utf8(output.stdout).unwrap();
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert_eq!(stdout, format!("{}\na b|c'd|", dir.to_string_lossy()));
        assert_eq!(stderr, "err\n");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    // 偽のシェルでは分からない、実際のシェルごとの差 (bash 3.2 は対話ログインシェルで fd 3 以降を閉じる) を確かめる
    #[test]
    fn remote_script_works_with_real_login_shells() {
        // Arrange: rc ファイルの無い HOME を使い、利用者の rc に左右されないようにする
        let home = std::env::temp_dir().join(format!("cli-agent-chat-home-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        let shells: Vec<&str> = ["/bin/zsh", "/bin/bash", "/bin/dash", "/bin/sh"]
            .into_iter()
            .filter(|shell| std::path::Path::new(shell).exists())
            .collect();
        assert!(!shells.is_empty());
        let run = |shell: &str, argv: &[&str]| {
            Command::new("sh")
                .arg("-c")
                .arg(remote_script(None, &strings(argv)))
                .env("SHELL", shell)
                .env("HOME", &home)
                .env_remove("ZDOTDIR")
                .env_remove("ENV")
                .env_remove("BASH_ENV")
                .output()
                .unwrap()
        };

        for shell in shells {
            // Act
            let ok = run(shell, &["sh", "-c", "printf out; printf err >&2"]);
            let missing = run(shell, &["cli-agent-chat-no-such-command"]);

            // Assert: 出力はそのまま届き、コマンドが無い時は理由が標準エラーに出る
            assert_eq!(String::from_utf8_lossy(&ok.stdout), "out", "stdout with {}", shell);
            assert_eq!(String::from_utf8_lossy(&ok.stderr), "err", "stderr with {}", shell);
            assert!(!missing.status.success(), "exit status with {}", shell);
            assert!(!missing.stderr.is_empty(), "error message with {}", shell);
        }

        // Act: SHELL が無い環境 (コンテナ) でも起動できる
        let without_shell = Command::new("sh")
            .arg("-c")
            .arg(remote_script(None, &strings(&["sh", "-c", "printf out"])))
            .env_remove("SHELL")
            .env("HOME", &home)
            .output()
            .unwrap();

        // Assert
        assert_eq!(String::from_utf8_lossy(&without_shell.stdout), "out");
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn remote_script_fails_when_working_directory_is_missing() {
        // Arrange
        let script = remote_script(Some("/nonexistent/cli-agent-chat"), &strings(&["echo", "started"]));

        // Act
        let output = Command::new("sh").arg("-c").arg(&script).output().unwrap();

        // Assert: 別のディレクトリで起動してしまわない
        assert!(!output.status.success());
        assert_eq!(String::from_utf8(output.stdout).unwrap(), "");
    }

    #[test]
    fn ssh_connector_quotes_remote_command_as_one_argument() {
        // Arrange
        let target = Target {
            name: "amedeo".to_string(),
            connection: Connection::Ssh("user@host".to_string()),
            working_directory: None,
            agents: ALL_AGENTS.to_vec(),
        };
        let remote_command = strings(&["sh", "-c", "echo 'a b'"]);

        // Act
        let args = connector(&target, false, &remote_command).unwrap();

        // Assert: 相手のシェルが解釈すると元の 3 引数に戻る
        assert_eq!(&args[..6], &strings(&["ssh", "-T", "-o", "BatchMode=yes", "--", "user@host"])[..]);
        assert_eq!(args.len(), 7);
        assert_eq!(sh_eval(&format!("printf '%s|' {}", args[6])), "sh|-c|echo 'a b'|");
    }

    #[test]
    fn kubernetes_connector_passes_options_and_argv() {
        // Arrange
        let target = kubernetes_target();
        let remote_command = strings(&["sh", "-c", "echo hi"]);

        // Act
        let chat = connector(&target, false, &remote_command).unwrap();
        let terminal = connector(&target, true, &remote_command).unwrap();

        // Assert
        assert_eq!(
            chat,
            strings(&[
                "kubectl", "--kubeconfig", "/k/config", "--context", "ctx", "--namespace", "ns", "exec", "-i",
                "deploy/dep", "--container", "main", "--", "sh", "-c", "echo hi",
            ])
        );
        assert_eq!(terminal[8], "-it");
    }

    #[test]
    fn build_targets_rejects_invalid_configs() {
        // Arrange
        let both = TargetConfig {
            kubernetes: Some(KubernetesConfig {
                kubeconfig: None,
                context: None,
                namespace: None,
                deployment: "dep".to_string(),
                container: None,
            }),
            ..ssh_config("both", "host")
        };
        let neither = TargetConfig { ssh: None, ..ssh_config("neither", "") };
        let kubernetes = |edit: fn(&mut KubernetesConfig)| {
            let mut config = KubernetesConfig {
                kubeconfig: Some("~/.kube/config".to_string()),
                context: Some("ctx".to_string()),
                namespace: Some("ns".to_string()),
                deployment: "dep".to_string(),
                container: Some("main".to_string()),
            };
            edit(&mut config);
            TargetConfig {
                ssh: None,
                kubernetes: Some(config),
                ..ssh_config("k", "")
            }
        };

        // Act / Assert
        assert!(build_targets(&[ssh_config("a", "host"), ssh_config("b", "user@host")]).is_ok());
        assert!(build_targets(&[ssh_config("local", "host")]).is_err());
        assert!(build_targets(&[ssh_config("a", "host"), ssh_config("a", "other")]).is_err());
        assert!(build_targets(&[ssh_config("a", "-oProxyCommand=id")]).is_err());
        assert!(build_targets(&[ssh_config("a", " ")]).is_err());
        assert!(build_targets(&[both]).is_err());
        assert!(build_targets(&[neither]).is_err());
        assert!(build_targets(&[kubernetes(|_| {})]).is_ok());
        assert!(build_targets(&[kubernetes(|c| c.kubeconfig = Some("--token=x".to_string()))]).is_err());
        assert!(build_targets(&[kubernetes(|c| c.context = Some("-x".to_string()))]).is_err());
        assert!(build_targets(&[kubernetes(|c| c.namespace = Some("-n".to_string()))]).is_err());
        assert!(build_targets(&[kubernetes(|c| c.deployment = "--".to_string())]).is_err());
        assert!(build_targets(&[kubernetes(|c| c.deployment = " ".to_string())]).is_err());
        assert!(build_targets(&[kubernetes(|c| c.container = Some("-c".to_string()))]).is_err());
    }

    #[test]
    fn target_agents_limit_what_can_be_started() {
        // Arrange
        let with_agents = |agents: Option<Vec<Agent>>| TargetConfig { agents, ..ssh_config("a", "host") };

        // Act
        let default = build_targets(&[with_agents(None)]).unwrap().remove(0);
        let claude_only = build_targets(&[with_agents(Some(vec![Agent::Claude]))]).unwrap().remove(0);

        // Assert: 省略時は両方。指定した時は、入っていないエージェントだけを断る。素のシェルは常に開ける
        assert!(default.check_agent(Agent::Claude).is_ok());
        assert!(default.check_agent(Agent::Codex).is_ok());
        assert!(claude_only.check_agent(Agent::Claude).is_ok());
        assert!(claude_only.check_agent(Agent::Codex).is_err());
        assert!(claude_only.check_agent(Agent::Shell).is_ok());
        assert!(Target::local(None).check_agent(Agent::Codex).is_ok());
        assert!(build_targets(&[with_agents(Some(vec![]))]).is_err());
        assert!(build_targets(&[with_agents(Some(vec![Agent::Shell]))]).is_err());
    }

    #[test]
    fn pty_initial_input_is_sent_only_to_local_shells() {
        // Arrange
        let local = Target::local(None);
        let remote = kubernetes_target();

        // Act / Assert
        assert_eq!(pty_initial_input(&local, Agent::Shell, Some("echo hi")), Some("echo hi".to_string()));
        assert_eq!(pty_initial_input(&local, Agent::Shell, None), None);
        assert_eq!(pty_initial_input(&local, Agent::Claude, Some("echo hi")), Some("claude".to_string()));
        assert_eq!(pty_initial_input(&remote, Agent::Codex, Some("echo hi")), None);
        assert_eq!(pty_initial_input(&remote, Agent::Shell, Some("echo hi")), None);
    }

    #[test]
    fn remote_pty_script_runs_agent_then_login_shell_in_working_directory() {
        // Arrange: 呼ばれた時のディレクトリと引数を記録するだけの偽のシェル
        let dir = std::env::temp_dir().join(format!("cli-agent-chat-pty-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let dir = std::fs::canonicalize(&dir).unwrap();
        let log = dir.join("log");
        let fake_shell = dir.join("fake-shell");
        std::fs::write(&fake_shell, format!("#!/bin/sh\necho \"$(pwd -P)|$*\" >> {}\n", sh_quote(log.to_str().unwrap())))
            .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&fake_shell, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let run = |working_directory: Option<&str>, agent: Agent| {
            let _ = std::fs::remove_file(&log);
            let status = Command::new("sh")
                .arg("-c")
                .arg(remote_pty_script(working_directory, agent))
                .env("SHELL", &fake_shell)
                .current_dir("/")
                .status()
                .unwrap();
            (status.success(), std::fs::read_to_string(&log).unwrap_or_default())
        };
        let here = dir.to_str().unwrap();

        // Act
        let with_agent = run(Some(here), Agent::Claude);
        let shell_only = run(Some(here), Agent::Shell);
        let without_directory = run(None, Agent::Codex);
        let missing_directory = run(Some("/nonexistent/cli-agent-chat"), Agent::Claude);

        // Assert
        assert_eq!(with_agent, (true, format!("{0}|-lic claude\n{0}|-l\n", here)));
        assert_eq!(shell_only, (true, format!("{}|-l\n", here)));
        assert_eq!(without_directory, (true, "/|-lic codex\n/|-l\n".to_string()));
        assert_eq!(missing_directory, (false, String::new()));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
