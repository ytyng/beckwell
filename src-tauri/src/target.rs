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
    // 権限確認を飛ばしてエージェントを起動する (Claude は --dangerously-skip-permissions、Codex は承認なし・サンドボックスなし)
    #[serde(default)]
    pub skip_permissions: bool,
    // ssh のエージェントフォワーディング (ssh だけ)。省略時は -a で無効にする。
    // Option なのは、Kubernetes の接続先に書かれた時に (false でも) 設定の誤りとして断るため
    pub forward_agent: Option<bool>,
    // タブと会話の先頭に出すアバター。http(s) の URL か、手元の画像ファイルのパス (avatar.rs)
    pub avatar: Option<String>,
    // op-bridge の逆トンネル (ssh だけ)。接続先の op が Mac の 1Password に読み取りを頼めるようにする
    pub op_bridge: Option<OpBridgeConfig>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OpBridgeConfig {
    // 接続先のホームディレクトリ。転送先のソケットは <remoteHome>/.op-bridge/ に作る。
    // ssh の -R は接続先の ~ を展開しないので、絶対パスで書く
    pub remote_home: String,
    // Mac 側のソケット名 (~/.op-bridge/<host>.sock)。承認ダイアログに出る名前でもある。省略時は接続先の name
    pub host: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct OpBridge {
    pub host: String,
    pub remote_home: String,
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
    pub skip_permissions: bool,
    pub forward_agent: bool,
    pub avatar: Option<crate::avatar::Avatar>,
    pub op_bridge: Option<OpBridge>,
}

impl Target {
    pub fn local(working_directory: Option<String>) -> Self {
        Target {
            name: LOCAL_TARGET.to_string(),
            connection: Connection::Local,
            working_directory,
            agents: ALL_AGENTS.to_vec(),
            // ローカルは config.yaml の targets に書けないので、手元で権限確認を飛ばす経路は無い
            skip_permissions: false,
            forward_agent: false,
            avatar: None,
            op_bridge: None,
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
    OpenCode,
    Pi,
    Aider,
    Shell,
}

// 接続先の agents を省略した時に使えるエージェント
const ALL_AGENTS: [Agent; 5] = [Agent::Claude, Agent::Codex, Agent::OpenCode, Agent::Pi, Agent::Aider];

// 権限確認を飛ばす時に足す引数。チャットの `codex app-server` にはターミナルの `--dangerously-bypass-approvals-and-sandbox`
// に当たるフラグが無いので、設定の上書き (-c) で渡す (thread/start の既定の承認方針とサンドボックスになる。codex 0.162 で確認)
const CLAUDE_SKIP_PERMISSIONS: &[&str] = &["--dangerously-skip-permissions"];
const CODEX_TERMINAL_SKIP_PERMISSIONS: &[&str] = &["--dangerously-bypass-approvals-and-sandbox"];
const CODEX_CHAT_SKIP_PERMISSIONS: &[&str] = &["-c", "approval_policy=\"never\"", "-c", "sandbox_mode=\"danger-full-access\""];
// aider の --yes-always も、シェルのコマンドの実行 (explicit_yes_required の確認) には no と答える
const AIDER_SKIP_PERMISSIONS: &[&str] = &["--yes-always"];

impl Agent {
    fn command(self) -> Option<&'static str> {
        match self {
            Agent::Claude => Some("claude"),
            Agent::Codex => Some("codex"),
            Agent::OpenCode => Some("opencode"),
            Agent::Pi => Some("pi"),
            Agent::Aider => Some("aider"),
            Agent::Shell => None,
        }
    }

    // ターミナルタブでエージェントを起動するコマンド行 (シェルに打ち込む)
    fn terminal_command(self, skip_permissions: bool) -> Option<String> {
        let command = self.command()?;
        let args: &[&str] = match (self, skip_permissions) {
            (Agent::Claude, true) => CLAUDE_SKIP_PERMISSIONS,
            (Agent::Codex, true) => CODEX_TERMINAL_SKIP_PERMISSIONS,
            (Agent::Aider, true) => AIDER_SKIP_PERMISSIONS,
            _ => &[],
        };
        Some(std::iter::once(command).chain(args.iter().copied()).collect::<Vec<_>>().join(" "))
    }

    // チャットタブで権限確認を飛ばす時に、起動コマンドに足す引数
    pub fn chat_skip_permissions_args(self) -> &'static [&'static str] {
        match self {
            Agent::Claude => CLAUDE_SKIP_PERMISSIONS,
            Agent::Codex => CODEX_CHAT_SKIP_PERMISSIONS,
            Agent::Aider => AIDER_SKIP_PERMISSIONS,
            // OpenCode は自分の設定 (permission) に従い、pi には権限の確認が無い
            Agent::OpenCode | Agent::Pi | Agent::Shell => &[],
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
                if config.forward_agent.is_some() {
                    return Err(format!("targets.{}.forwardAgent: only ssh targets can forward the agent", name));
                }
                if config.op_bridge.is_some() {
                    return Err(format!("targets.{}.opBridge: only ssh targets can use op-bridge", name));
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
                        "targets.{}.agents: list at least one of \"claude\", \"codex\", \"opencode\", \"pi\" and \"aider\"",
                        name
                    ));
                }
                agents.clone()
            }
        };

        let avatar = match &config.avatar {
            Some(value) => Some(crate::avatar::parse(&format!("targets.{}.avatar", name), value)?),
            None => None,
        };

        let op_bridge = match &config.op_bridge {
            Some(op) => Some(build_op_bridge(name, op)?),
            None => None,
        };

        targets.push(Target {
            name: name.to_string(),
            connection,
            working_directory: config.working_directory.clone().filter(|d| !d.trim().is_empty()),
            agents,
            skip_permissions: config.skip_permissions,
            forward_agent: config.forward_agent.unwrap_or(false),
            avatar,
            op_bridge,
        });
    }
    Ok(targets)
}

// ソケットのパスは `-R <remote>:<local>` に入れる。ssh は `:` で区切り、`\\` をエスケープとして消費する。
// 空白は home-files の `$(op-bridge ssh-forward-arg ...)` と同じく断っておく
fn unsafe_in_forward(path: &str) -> bool {
    path.contains(':') || path.contains('\\') || path.chars().any(char::is_whitespace)
}

fn build_op_bridge(name: &str, config: &OpBridgeConfig) -> Result<OpBridge, String> {
    let home = config.remote_home.trim_end_matches('/');
    if !home.starts_with('/') || unsafe_in_forward(home) {
        return Err(format!(
            "targets.{}.opBridge.remoteHome must be an absolute path without ':', '\\' or spaces: {}",
            name, config.remote_home
        ));
    }
    let host = config.host.clone().unwrap_or_else(|| name.to_string());
    let valid_label = !host.is_empty()
        && host.len() <= 64
        && !host.starts_with('.')
        && host.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    if !valid_label {
        return Err(format!(
            "targets.{}.opBridge.host: use letters, digits, '.', '_' or '-': {}",
            name, host
        ));
    }
    Ok(OpBridge { host, remote_home: home.to_string() })
}

fn op_bridge_socket_dir() -> Option<std::path::PathBuf> {
    dirs::home_dir().map(|h| h.join(".op-bridge"))
}

// ssh に足す `-o ControlPath=none -R <remote>:<local>`。ControlPath=none は、接続共有 (ControlMaster) の親接続に
// 転送を載せないため (載るとタブを閉じても転送が残る)。Mac 側で op-bridge daemon が動いていない (ソケットが無い) 時は何も足さない。
// 転送先のソケットは ssh ごとに別の名前にする。sshd は切断時にソケットのファイルを消さないので、
// 同じ名前だと次の接続が bind に失敗する (接続先の op-bridge が、繋がらないソケットを消して生きているものを探す)
fn op_bridge_forward(op: &OpBridge, local_dir: &std::path::Path) -> Option<[String; 4]> {
    use std::os::unix::fs::FileTypeExt;
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQUENCE: AtomicU64 = AtomicU64::new(0);
    let local = local_dir.join(format!("{}.sock", op.host));
    let is_socket = std::fs::symlink_metadata(&local).is_ok_and(|m| m.file_type().is_socket());
    let local = local.to_string_lossy().into_owned();
    if !is_socket || unsafe_in_forward(&local) {
        return None;
    }
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    let remote = format!(
        "{}/.op-bridge/beckwell-{}-{:08x}-{}.sock",
        op.remote_home,
        std::process::id(),
        nanos,
        SEQUENCE.fetch_add(1, Ordering::Relaxed)
    );
    Some(["-o".to_string(), "ControlPath=none".to_string(), "-R".to_string(), format!("{}:{}", remote, local)])
}

pub fn expand_home(path: &str) -> String {
    if path == "~" || path.starts_with("~/") {
        if let Some(home) = dirs::home_dir() {
            return format!("{}{}", home.to_string_lossy(), &path[1..]);
        }
    }
    path.to_string()
}

pub(crate) fn sh_quote(value: &str) -> String {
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

// argv を起動する sh スクリプト (手元でも、接続先の側でも使う)。
// PATH を .zshrc などの対話シェル用の rc ファイルでしか通していない環境があるので、対話ログインシェル (-lic) を経由する。
// rc ファイルが出力するもの (バナーや「no job control」の警告) が JSON 行の中継に混ざらないよう、
// rc の実行中は標準出力と標準エラーを捨て、コマンドを exec する時に fd 3 / 4 から元へ戻す。
// 途中は全て exec で置き換えるので、このスクリプトを起動したプロセスの PID が、最後に起動するプログラムの PID になる
// (アプリはその PID に SIGTERM を送る)。
// ただし bash 3.2 (macOS の /bin/bash) は対話ログインシェルの起動時に fd 3 以降を閉じるので、
// 先に fd 3 へ書けるかを試し、書けなければ非対話のログインシェル (-lc) にする
fn launch_script(working_directory: Option<&str>, argv: &[String]) -> String {
    let mut script = String::new();
    if let Some(directory) = working_directory {
        script.push_str(&format!("cd -- {} || exit 1\n", cd_argument(directory)));
    }
    // rc には標準入力も見せない (rc が読むと、最初の JSON 行が失われる)。rc が cd しても、exec の前に元のディレクトリへ戻る
    script.push_str(concat!(
        "exec 3>&1 4>&2 5<&0 1>/dev/null 2>/dev/null </dev/null\n",
        "s=\"", login_shell!(), "\"\n",
        "if \"$s\" -lic ': >&3' </dev/null; then f=-lic\n",
        "elif \"$s\" -lc ': >&3' </dev/null; then f=-lc\n",
        "else echo \"beckwell: the login shell $s cannot start the command\" >&4; exit 1\n",
        "fi\n",
        "exec \"$s\" \"$f\" 'cd -- \"$1\" 2>&4 || exit 1; shift; exec \"$@\" 0<&5 1>&3 2>&4 3>&- 4>&- 5<&-' sh \"$PWD\"",
    ));
    for arg in argv {
        script.push(' ');
        script.push_str(&sh_quote(arg));
    }
    script
}

// 手元で起動するプログラムと引数 (ssh / kubectl)。ローカルの接続先では None。
// op_bridge_dir は Mac 側の op-bridge のソケットのディレクトリ。タブが開いている間続く接続 (ターミナル・チャットの
// エージェント) にだけ渡し、op-bridge の逆トンネルを付ける (一覧の取得などの短い ssh に付けると、
// 終わるたびに使えないソケットが接続先に残る)
fn connector(target: &Target, tty: bool, op_bridge_dir: Option<&std::path::Path>, remote_command: &[String]) -> Option<Vec<String>> {
    match &target.connection {
        Connection::Local => None,
        Connection::Ssh(destination) => {
            let mut args = vec!["ssh".to_string()];
            if tty {
                args.push("-t".into());
            } else {
                // パイプで繋ぐ時はパスワードなどを尋ねられても答えられないので、尋ねずに失敗させる。
                // 回線が黙って切れた時に 1 分ほどで気づけるよう、キープアライブを送る (チャットタブは切断を待つ以外に知る手段が無い)
                args.extend([
                    "-T".into(),
                    "-o".into(),
                    "BatchMode=yes".into(),
                    "-o".into(),
                    "ServerAliveInterval=15".into(),
                    "-o".into(),
                    "ServerAliveCountMax=4".into(),
                ]);
            }
            // 無効の時も -a を明示する。~/.ssh/config の ForwardAgent yes が効かないように
            args.push(if target.forward_agent { "-A" } else { "-a" }.into());
            if let (Some(op), Some(dir)) = (&target.op_bridge, op_bridge_dir) {
                if let Some(forward) = op_bridge_forward(op, dir) {
                    args.extend(forward);
                }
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
// GUI アプリはシェルの PATH を引き継がないので、手元で起動するもの (claude / codex / ssh / kubectl) も
// launch_script で対話ログインシェル経由にする (開発時はターミナルの PATH を引き継ぐので、-lc でも見つかってしまう)。
// スクリプトは最後まで exec で置き換えるので、子プロセスの PID は起動したプログラム自身を指す
pub fn pipe_command(target: &Target, working_directory: Option<&str>, argv: &[String]) -> Command {
    pipe_command_with(target, working_directory, argv, None)
}

// チャットタブのエージェント用。タブが開いている間続くので、op-bridge の逆トンネルを付ける
pub fn agent_pipe_command(target: &Target, working_directory: Option<&str>, argv: &[String]) -> Command {
    pipe_command_with(target, working_directory, argv, op_bridge_socket_dir().as_deref())
}

fn pipe_command_with(
    target: &Target,
    working_directory: Option<&str>,
    argv: &[String],
    op_bridge_dir: Option<&std::path::Path>,
) -> Command {
    let remote_command = vec![
        "sh".to_string(),
        "-c".to_string(),
        launch_script(working_directory, argv),
    ];
    let script = match connector(target, false, op_bridge_dir, &remote_command) {
        Some(args) => launch_script(None, &args),
        None => launch_script(working_directory, argv),
    };
    let mut command = Command::new("/bin/sh");
    command.arg("-c").arg(script).env("SHELL", local_shell());
    command
}

// 接続先の側でターミナル用のシェルを開く sh スクリプト。作業ディレクトリへ移動し、エージェントを選んでいれば
// 対話ログインシェル経由で実行し、それが終わったらログインシェルに移る。
// シェルが開いてからコマンドを打ち込む方法は取らない。ssh がパスワードやホスト鍵の確認を尋ねた時、
// 先に送った入力がその応答として読まれてしまう
fn remote_pty_script(working_directory: Option<&str>, agent: Agent, skip_permissions: bool) -> String {
    let mut script = String::new();
    if let Some(directory) = working_directory {
        script.push_str(&format!("cd -- {} || exit 1\n", cd_argument(directory)));
    }
    script.push_str(concat!("s=\"", login_shell!(), "\"\n"));
    if let Some(command) = agent.terminal_command(skip_permissions) {
        script.push_str(&format!("\"$s\" -lic {}\n", sh_quote(&command)));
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
        remote_pty_script(target.working_directory.as_deref(), agent, target.skip_permissions),
    ];
    match connector(target, true, op_bridge_socket_dir().as_deref(), &remote_command) {
        Some(args) => {
            // ssh / kubectl も対話ログインシェルの PATH で探す。端末に繋がっているので、rc の出力はそのまま見せる
            command.args(["-lic", "exec \"$@\"", "sh"]);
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
// リモートでは pty_command が起動時のコマンドとして渡すので、何も送らない。
// restore_cwd の時は、rc ファイルが cd していても指定のディレクトリへ戻す。ディレクトリ名は打ち込まず、
// 環境変数 (CWD_ENV。spawn_shell が設定する) で渡す。キー入力として送ると、クォートしても名前の中の制御文字
// (Ctrl-U など。ロケールが UTF-8 でなければ多バイト文字の途中のバイトも) を行エディタが編集キーとして解釈し、
// 後ろの文字がコマンドとして実行される (ディレクトリ名は他人が付けたものでありうる)
pub const CWD_ENV: &str = "BECKWELL_CWD";

pub fn pty_initial_input(target: &Target, agent: Agent, startup_command: Option<&str>, restore_cwd: bool) -> Option<String> {
    if !target.is_local() {
        return None;
    }
    let input = match agent.terminal_command(target.skip_permissions) {
        Some(command) => Some(command),
        None => startup_command.map(|c| c.to_string()),
    };
    if !restore_cwd {
        return input;
    }
    let cd = format!("cd -- \"${}\"", CWD_ENV);
    Some(match input {
        Some(input) => format!("{} && {}", cd, input),
        None => cd,
    })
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
            skip_permissions: false,
            forward_agent: None,
            avatar: None,
            op_bridge: None,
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
            skip_permissions: false,
            forward_agent: false,
            avatar: None,
            op_bridge: None,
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
    fn launch_script_runs_argv_and_hides_rc_output() {
        // Arrange: rc ファイルの代わりに、標準出力と標準エラーへ書いてから argv を exec する偽のシェルを使う
        let dir = std::env::temp_dir().join(format!("beckwell-test-{}", std::process::id()));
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
        let script = launch_script(Some(dir.to_str().unwrap()), &argv);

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
    fn launch_script_works_with_real_login_shells() {
        // Arrange: rc ファイルの無い HOME を使い、利用者の rc に左右されないようにする
        let home = std::env::temp_dir().join(format!("beckwell-home-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        let shells: Vec<&str> = ["/bin/zsh", "/bin/bash", "/bin/dash", "/bin/sh"]
            .into_iter()
            .filter(|shell| std::path::Path::new(shell).exists())
            .collect();
        assert!(!shells.is_empty());
        let run = |shell: &str, argv: &[&str]| {
            Command::new("sh")
                .arg("-c")
                .arg(launch_script(None, &strings(argv)))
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
            let missing = run(shell, &["beckwell-no-such-command"]);

            // Assert: 出力はそのまま届き、コマンドが無い時は理由が標準エラーに出る
            assert_eq!(String::from_utf8_lossy(&ok.stdout), "out", "stdout with {}", shell);
            assert_eq!(String::from_utf8_lossy(&ok.stderr), "err", "stderr with {}", shell);
            assert!(!missing.status.success(), "exit status with {}", shell);
            assert!(!missing.stderr.is_empty(), "error message with {}", shell);
        }

        // Act: SHELL が無い環境 (コンテナ) でも起動できる
        let without_shell = Command::new("sh")
            .arg("-c")
            .arg(launch_script(None, &strings(&["sh", "-c", "printf out"])))
            .env_remove("SHELL")
            .env("HOME", &home)
            .output()
            .unwrap();

        // Assert
        assert_eq!(String::from_utf8_lossy(&without_shell.stdout), "out");
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn launch_script_fails_when_working_directory_is_missing() {
        // Arrange
        let script = launch_script(Some("/nonexistent/beckwell"), &strings(&["echo", "started"]));

        // Act
        let output = Command::new("sh").arg("-c").arg(&script).output().unwrap();

        // Assert: 別のディレクトリで起動してしまわない
        assert!(!output.status.success());
        assert_eq!(String::from_utf8(output.stdout).unwrap(), "");
    }

    // GUI から起動したアプリと同じく、PATH に何も通っていない状態から、ログインシェルの rc が通す PATH でコマンドを見つける
    #[test]
    fn pipe_command_finds_local_command_through_interactive_login_shell() {
        // Arrange: 対話シェルの rc (.zshrc) でだけ PATH を通す HOME を作る
        let home = std::env::temp_dir().join(format!("beckwell-pipe-{}", std::process::id()));
        let bin = home.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let tool = bin.join("beckwell-test-tool");
        std::fs::write(&tool, "#!/bin/sh\nprintf 'tool:%s' \"$1\"\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        std::fs::write(home.join(".zshrc"), "echo rc-banner\nexport PATH=\"$HOME/bin:$PATH\"\n").unwrap();
        if !std::path::Path::new("/bin/zsh").exists() {
            return;
        }

        // Act
        let output = pipe_command(&Target::local(None), None, &strings(&["beckwell-test-tool", "a b"]))
            .env_clear()
            .env("HOME", &home)
            .env("SHELL", "/bin/zsh")
            .env("PATH", "/usr/bin:/bin")
            .output()
            .unwrap();

        // Assert: rc の出力は混ざらず、コマンドの出力だけが届く
        assert_eq!(String::from_utf8_lossy(&output.stdout), "tool:a b");
        assert!(output.status.success());
        std::fs::remove_dir_all(&home).unwrap();
    }

    // .zshrc でだけ PATH を通し、cd と標準入力の読み取りも行う HOME。bin に置いたコマンドが PATH から見つかる
    fn home_with_interfering_rc(name: &str, commands: &[(&str, &str)]) -> std::path::PathBuf {
        let home = std::env::temp_dir().join(format!("beckwell-{}-{}", name, std::process::id()));
        let bin = home.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        for (command, body) in commands {
            let path = bin.join(command);
            std::fs::write(&path, body).unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            }
        }
        std::fs::write(
            home.join(".zshrc"),
            "echo rc-banner\nexport PATH=\"$HOME/bin:$PATH\"\ncd /\nread -t 1 swallowed\n",
        )
        .unwrap();
        std::fs::canonicalize(&home).unwrap()
    }

    fn run_with_stdin(mut command: Command, home: &std::path::Path, input: &str) -> (u32, std::process::Output) {
        let mut child = command
            .env_clear()
            .env("HOME", home)
            .env("SHELL", "/bin/zsh")
            .env("PATH", "/usr/bin:/bin")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let pid = child.id();
        {
            use std::io::Write;
            child.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
        }
        (pid, child.wait_with_output().unwrap())
    }

    // アプリは起動した子プロセスの PID に SIGTERM を送るので、最後に動くプログラムがその PID でなければならない。
    // rc が cd や標準入力の読み取りをしても、作業ディレクトリと最初の入力行は保たれる
    #[test]
    fn pipe_command_keeps_pid_directory_and_stdin_for_local_target() {
        if !std::path::Path::new("/bin/zsh").exists() {
            return;
        }
        // Arrange
        let home = home_with_interfering_rc("local", &[("report", "#!/bin/sh\necho \"$$|$(pwd -P)|$(cat)\"\n")]);
        let command = pipe_command(&Target::local(None), Some(home.to_str().unwrap()), &strings(&["report"]));

        // Act
        let (pid, output) = run_with_stdin(command, &home, "first line\n");

        // Assert
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            format!("{}|{}|first line\n", pid, home.to_string_lossy())
        );
        std::fs::remove_dir_all(&home).unwrap();
    }

    // リモートの経路では、手元のスクリプトの中に、接続先で実行するスクリプトが入れ子になる。
    // 偽の ssh (引数を連結して sh に解釈させる。接続先のログインシェルの代わり) で、引用が 2 段を通って元に戻ることを確かめる
    #[test]
    fn pipe_command_passes_nested_script_through_ssh() {
        if !std::path::Path::new("/bin/zsh").exists() {
            return;
        }
        // Arrange
        let home = home_with_interfering_rc(
            "ssh",
            &[
                ("ssh", "#!/bin/sh\n[ \"${10}\" = user@host ] || exit 9\nshift 10\nexec sh -c \"$*\"\n"),
                ("report", "#!/bin/sh\necho \"$(pwd -P)|$1|$(cat)\"\n"),
            ],
        );
        let target = Target {
            name: "remote".to_string(),
            connection: Connection::Ssh("user@host".to_string()),
            working_directory: None,
            agents: ALL_AGENTS.to_vec(),
            skip_permissions: false,
            forward_agent: false,
            avatar: None,
            op_bridge: None,
        };
        let argument = "it's \"a\" $HOME `id` ; b";
        let command = pipe_command(&target, Some(home.to_str().unwrap()), &strings(&["report", argument]));

        // Act
        let (_, output) = run_with_stdin(command, &home, "first line\n");

        // Assert
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            format!("{}|{}|first line\n", home.to_string_lossy(), argument)
        );
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn ssh_connector_quotes_remote_command_as_one_argument() {
        // Arrange
        let target = Target {
            name: "amedeo".to_string(),
            connection: Connection::Ssh("user@host".to_string()),
            working_directory: None,
            agents: ALL_AGENTS.to_vec(),
            skip_permissions: false,
            forward_agent: false,
            avatar: None,
            op_bridge: None,
        };
        let remote_command = strings(&["sh", "-c", "echo 'a b'"]);

        // Act
        let args = connector(&target, false, None, &remote_command).unwrap();

        // Assert: 相手のシェルが解釈すると元の 3 引数に戻る
        assert_eq!(
            &args[..11],
            &strings(&["ssh", "-T", "-o", "BatchMode=yes", "-o", "ServerAliveInterval=15", "-o", "ServerAliveCountMax=4", "-a", "--", "user@host"])[..]
        );
        assert_eq!(args.len(), 12);
        assert_eq!(sh_eval(&format!("printf '%s|' {}", args[11])), "sh|-c|echo 'a b'|");
    }

    #[test]
    fn op_bridge_is_validated_and_only_for_ssh() {
        // Arrange
        let op = |home: &str, host: Option<&str>| {
            Some(OpBridgeConfig { remote_home: home.to_string(), host: host.map(str::to_string) })
        };
        let with = |op_bridge| TargetConfig { op_bridge, ..ssh_config("amedeo", "user@host") };

        // Act
        let defaulted = build_targets(&[with(op("/home/ytyng/", None))]).unwrap();
        let named = build_targets(&[with(op("/home/ytyng", Some("amedeo-2")))]).unwrap();

        // Assert
        assert_eq!(defaulted[0].op_bridge, Some(OpBridge { host: "amedeo".into(), remote_home: "/home/ytyng".into() }));
        assert_eq!(named[0].op_bridge.as_ref().unwrap().host, "amedeo-2");
        for bad in [op("home/ytyng", None), op("/home/a:b", None), op("/home/a b", None), op("/home/a\\b", None), op("/home/a", Some("../x"))] {
            assert!(build_targets(&[with(bad)]).unwrap_err().contains("opBridge"));
        }
        let kubernetes = TargetConfig {
            ssh: None,
            kubernetes: Some(KubernetesConfig {
                kubeconfig: None,
                context: None,
                namespace: None,
                deployment: "dep".to_string(),
                container: None,
            }),
            op_bridge: op("/home/a", None),
            ..ssh_config("k", "unused")
        };
        assert!(build_targets(&[kubernetes]).unwrap_err().contains("opBridge"));
    }

    #[test]
    fn op_bridge_forward_needs_the_mac_socket_and_names_each_session_uniquely() {
        // Arrange
        let dir = std::env::temp_dir().join(format!("beckwell-op-bridge-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let op = OpBridge { host: "amedeo".into(), remote_home: "/home/ytyng".into() };
        let without_daemon = op_bridge_forward(&op, &dir);
        let socket = dir.join("amedeo.sock");
        let _listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();

        // Act
        let a = op_bridge_forward(&op, &dir).unwrap();
        let b = op_bridge_forward(&op, &dir).unwrap();

        // Assert
        assert_eq!(without_daemon, None);
        assert_eq!(a[..3], ["-o", "ControlPath=none", "-R"]);
        let (remote, local) = a[3].split_once(':').unwrap();
        assert!(remote.starts_with("/home/ytyng/.op-bridge/beckwell-") && remote.ends_with(".sock"), "{}", remote);
        assert_eq!(local, socket.to_string_lossy());
        assert_ne!(a[3], b[3]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn op_bridge_forward_goes_only_on_connections_given_the_socket_dir() {
        // Arrange
        let dir = std::env::temp_dir().join(format!("beckwell-op-bridge-connector-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let _listener = std::os::unix::net::UnixListener::bind(dir.join("amedeo.sock")).unwrap();
        let config = TargetConfig {
            op_bridge: Some(OpBridgeConfig { remote_home: "/home/ytyng".into(), host: None }),
            ..ssh_config("amedeo", "user@host")
        };
        let target = build_targets(&[config]).unwrap().remove(0);
        let without = build_targets(&[ssh_config("plain", "user@host")]).unwrap().remove(0);
        let remote_command = strings(&["true"]);

        // Act
        let long_lived = connector(&target, false, Some(&dir), &remote_command).unwrap();
        let short_lived = connector(&target, false, None, &remote_command).unwrap();
        let not_configured = connector(&without, true, Some(&dir), &remote_command).unwrap();

        // Assert: -R は宛先 (--) より前に入る
        let r = long_lived.iter().position(|a| a == "-R").expect("long-lived ssh gets -R");
        assert_eq!(long_lived[r - 2..r], strings(&["-o", "ControlPath=none"])[..]);
        assert!(r < long_lived.iter().position(|a| a == "--").unwrap());
        assert!(!short_lived.iter().any(|a| a == "-R"));
        assert!(!not_configured.iter().any(|a| a == "-R"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn forward_agent_switches_the_ssh_option_and_is_only_for_ssh() {
        // Arrange
        let on = TargetConfig { forward_agent: Some(true), ..ssh_config("a", "user@host") };
        let targets = build_targets(&[on, ssh_config("b", "user@host")]).unwrap();
        let remote_command = strings(&["sh", "-c", "true"]);

        // Act
        let on_chat = connector(&targets[0], false, None, &remote_command).unwrap();
        let on_terminal = connector(&targets[0], true, None, &remote_command).unwrap();
        let off_terminal = connector(&targets[1], true, None, &remote_command).unwrap();

        // Assert: 既定は -a を明示して無効にする。Kubernetes には false でも書けない
        assert_eq!(&on_chat[..4], &strings(&["ssh", "-T", "-o", "BatchMode=yes"])[..]);
        assert_eq!(&on_chat[8..11], &strings(&["-A", "--", "user@host"])[..]);
        assert_eq!(&on_terminal[..5], &strings(&["ssh", "-t", "-A", "--", "user@host"])[..]);
        assert_eq!(&off_terminal[..5], &strings(&["ssh", "-t", "-a", "--", "user@host"])[..]);
        let kubernetes = TargetConfig {
            ssh: None,
            kubernetes: Some(KubernetesConfig {
                kubeconfig: None,
                context: None,
                namespace: None,
                deployment: "dep".to_string(),
                container: None,
            }),
            forward_agent: Some(true),
            ..ssh_config("k", "unused")
        };
        assert!(build_targets(&[kubernetes.clone()]).unwrap_err().contains("forwardAgent"));
        let kubernetes_false = TargetConfig { forward_agent: Some(false), ..kubernetes.clone() };
        assert!(build_targets(&[kubernetes_false]).unwrap_err().contains("forwardAgent"));
        let kubernetes_omitted = TargetConfig { forward_agent: None, ..kubernetes };
        assert!(!build_targets(&[kubernetes_omitted]).unwrap().remove(0).forward_agent);
    }

    #[test]
    fn kubernetes_connector_passes_options_and_argv() {
        // Arrange
        let target = kubernetes_target();
        let remote_command = strings(&["sh", "-c", "echo hi"]);

        // Act
        let chat = connector(&target, false, None, &remote_command).unwrap();
        let terminal = connector(&target, true, None, &remote_command).unwrap();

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
    fn avatar_is_parsed_per_target_and_invalid_values_reject_the_config() {
        let url = TargetConfig { avatar: Some("https://example.com/york.png".into()), ..ssh_config("a", "host") };
        let file = TargetConfig { avatar: Some("/icons/york.jpg".into()), ..ssh_config("b", "host") };
        let targets = build_targets(&[url, file, ssh_config("c", "host")]).unwrap();
        assert_eq!(targets[0].avatar, Some(crate::avatar::Avatar::Url("https://example.com/york.png".into())));
        assert_eq!(targets[1].avatar, Some(crate::avatar::Avatar::File("/icons/york.jpg".into())));
        assert_eq!(targets[2].avatar, None);

        let bad = TargetConfig { avatar: Some("file:///etc/passwd".into()), ..ssh_config("a", "host") };
        assert!(build_targets(&[bad]).unwrap_err().contains("targets.a.avatar"));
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
    fn skip_permissions_is_read_per_target_and_off_by_default() {
        // Arrange
        let on = TargetConfig { skip_permissions: true, ..ssh_config("a", "host") };
        let off = ssh_config("b", "host");

        // Act
        let targets = build_targets(&[on, off]).unwrap();

        // Assert
        assert!(targets[0].skip_permissions);
        assert!(!targets[1].skip_permissions);
        assert!(!Target::local(None).skip_permissions);
    }

    #[test]
    fn skip_permissions_adds_each_agents_flag_to_local_terminal_input() {
        // Arrange
        let mut local = Target::local(None);
        local.skip_permissions = true;

        // Act / Assert: 素のシェルの startupCommand には何も付けない
        assert_eq!(
            pty_initial_input(&local, Agent::Claude, Some("echo hi"), false),
            Some("claude --dangerously-skip-permissions".to_string())
        );
        assert_eq!(
            pty_initial_input(&local, Agent::Codex, None, true),
            Some("cd -- \"$BECKWELL_CWD\" && codex --dangerously-bypass-approvals-and-sandbox".to_string())
        );
        assert_eq!(pty_initial_input(&local, Agent::Shell, Some("echo hi"), false), Some("echo hi".to_string()));
    }

    #[test]
    fn pty_initial_input_is_sent_only_to_local_shells() {
        // Arrange
        let local = Target::local(None);
        let remote = kubernetes_target();

        // Act / Assert
        assert_eq!(pty_initial_input(&local, Agent::Shell, Some("echo hi"), false), Some("echo hi".to_string()));
        assert_eq!(pty_initial_input(&local, Agent::Shell, None, false), None);
        assert_eq!(pty_initial_input(&local, Agent::Claude, Some("echo hi"), false), Some("claude".to_string()));
        assert_eq!(pty_initial_input(&remote, Agent::Codex, Some("echo hi"), true), None);
        assert_eq!(pty_initial_input(&remote, Agent::Shell, Some("echo hi"), true), None);
    }

    #[test]
    fn pty_initial_input_restores_explicit_directory_before_agent() {
        // Arrange: rc ファイルが移動した後のシェルを再現する。ディレクトリ名には、打ち込むと行エディタが
        // 編集キーとして解釈する制御文字 (Ctrl-U) を含める
        let local = Target::local(None);
        let directory = std::env::temp_dir().canonicalize().unwrap().join(format!("beckwell-cd-\u{15}touch pwned #-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();

        // Act: エージェントの代わりに pwd を実行する
        let input = pty_initial_input(&local, Agent::Shell, Some("pwd"), true).unwrap();
        let output = Command::new("/bin/sh").args(["-c", &input]).env(CWD_ENV, &directory).current_dir("/").output().unwrap();
        let _ = std::fs::remove_dir(&directory);

        // Assert: ディレクトリ名は打ち込む文字に含まれない
        assert!(output.status.success());
        assert_eq!(String::from_utf8_lossy(&output.stdout).trim_end_matches('\n'), directory.to_str().unwrap());
        assert!(!input.contains("pwned"));
        assert_eq!(pty_initial_input(&local, Agent::Codex, None, true), Some("cd -- \"$BECKWELL_CWD\" && codex".to_string()));
    }

    #[test]
    fn remote_pty_script_runs_agent_then_login_shell_in_working_directory() {
        // Arrange: 呼ばれた時のディレクトリと引数を記録するだけの偽のシェル
        let dir = std::env::temp_dir().join(format!("beckwell-pty-{}", std::process::id()));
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
        let run = |working_directory: Option<&str>, agent: Agent, skip_permissions: bool| {
            let _ = std::fs::remove_file(&log);
            let status = Command::new("sh")
                .arg("-c")
                .arg(remote_pty_script(working_directory, agent, skip_permissions))
                .env("SHELL", &fake_shell)
                .current_dir("/")
                .status()
                .unwrap();
            (status.success(), std::fs::read_to_string(&log).unwrap_or_default())
        };
        let here = dir.to_str().unwrap();

        // Act
        let with_agent = run(Some(here), Agent::Claude, false);
        let shell_only = run(Some(here), Agent::Shell, false);
        let without_directory = run(None, Agent::Codex, false);
        let missing_directory = run(Some("/nonexistent/beckwell"), Agent::Claude, false);
        let claude_skipping = run(Some(here), Agent::Claude, true);
        let codex_skipping = run(None, Agent::Codex, true);
        let shell_skipping = run(Some(here), Agent::Shell, true);

        // Assert
        assert_eq!(with_agent, (true, format!("{0}|-lic claude\n{0}|-l\n", here)));
        assert_eq!(shell_only, (true, format!("{}|-l\n", here)));
        assert_eq!(without_directory, (true, "/|-lic codex\n/|-l\n".to_string()));
        assert_eq!(missing_directory, (false, String::new()));
        // skipPermissions は各エージェントのフラグを足す。素のシェルには何も付けない
        assert_eq!(claude_skipping, (true, format!("{0}|-lic claude --dangerously-skip-permissions\n{0}|-l\n", here)));
        assert_eq!(codex_skipping, (true, "/|-lic codex --dangerously-bypass-approvals-and-sandbox\n/|-l\n".to_string()));
        assert_eq!(shell_skipping, (true, format!("{}|-l\n", here)));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
