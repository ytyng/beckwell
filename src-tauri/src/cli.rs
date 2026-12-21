use serde::Serialize;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager};

use crate::notify;
use crate::target::{self, Agent, Target};
use crate::TabMode;

pub const CLI_LINK_PATH: &str = "/usr/local/bin/beckwell";

const USAGE: &str = "\
Usage: beckwell [options] [DIRECTORY]

Without options, brings the window to the front.
DIRECTORY opens a new tab in that local working directory (relative to the caller).

Options:
  -p, --preset-message <TEXT>  Open a new tab with TEXT in the message input
  -s, --submit                 Send the message right away instead of leaving it in
                               the input (chat only; needs a message)
  -t, --new-tab                Open a new tab with an empty message input
      --target <NAME>          Target of the new tab (default: local)
      --mode <chat|terminal>   Screen of the new tab (default: chat)
      --agent <claude|codex|opencode|shell>
                               What the new tab starts (default: claude)
      --title <TEXT>           Name of the new tab (kept until you rename the tab)
      --summary <TEXT>         Summary of the new tab (kept; the generated summary
                               does not replace it)
      --notify                 Show an OS notification with the title and the summary
                               when the tab opens
      --license                Print Beckwell's license and the third-party notices
  -h, --help                   Show this help

If standard input is a pipe or a file and neither --preset-message nor
--new-tab is given, its contents are used as the preset message (also with DIRECTORY).
--target / --mode / --agent / --title / --summary / --notify are ignored unless a new
tab is opened.";

#[derive(Debug, Default, PartialEq)]
pub struct Options {
    pub help: bool,
    pub license: bool,
    pub new_tab: bool,
    pub submit: bool,
    pub notify: bool,
    pub message: Option<String>,
    pub cwd: Option<String>,
    pub target: Option<String>,
    pub mode: Option<TabMode>,
    pub agent: Option<Agent>,
    pub title: Option<String>,
    pub summary: Option<String>,
}

impl Options {
    fn opens_tab(&self) -> bool {
        self.new_tab || self.message.is_some() || self.cwd.is_some()
    }

    fn reads_stdin(&self) -> bool {
        !self.new_tab && self.message.is_none()
    }

    fn has_tab_spec(&self) -> bool {
        self.target.is_some() || self.mode.is_some() || self.agent.is_some() || self.title.is_some() || self.summary.is_some() || self.notify
    }
}

// フロントが開くタブ。message は入力欄に入れておく文字 (submit なら、エージェントの準備ができ次第送る文字)。
// title / summary はタブに固定する名前と要約 (1 行にして上限で切るのはフロント。tab-bar.ts)
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TabRequest {
    pub target: String,
    pub mode: TabMode,
    pub agent: Agent,
    pub message: Option<String>,
    pub submit: bool,
    // Rust が通知を出すだけで、フロントは使わない
    #[serde(skip)]
    pub notify: bool,
    pub cwd: Option<String>,
    pub title: Option<String>,
    pub summary: Option<String>,
}

// フロントが受け取る前に届いた要求 (起動時の引数と、起動済みのインスタンスに渡された引数)
#[derive(Default)]
pub struct CliState {
    pending: Mutex<Vec<TabRequest>>,
}

// args は argv[0] を含まない
pub fn parse_args<I: IntoIterator<Item = String>>(args: I) -> Result<Options, String> {
    let mut options = Options::default();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let (name, inline_value) = match arg.split_once('=') {
            Some((name, value)) if name.starts_with("--") => (name.to_string(), Some(value.to_string())),
            _ => (arg.clone(), None),
        };
        // --submit=false を「送信する」と読まない
        if inline_value.is_some() && matches!(name.as_str(), "--help" | "--license" | "--new-tab" | "--submit" | "--notify") {
            return Err(format!("{} does not take a value", name));
        }
        match name.as_str() {
            "-h" | "--help" => options.help = true,
            "--license" => options.license = true,
            "-t" | "--new-tab" => options.new_tab = true,
            "-s" | "--submit" => options.submit = true,
            "--notify" => options.notify = true,
            "-p" | "--preset-message" | "--target" | "--mode" | "--agent" | "--cwd" | "--title" | "--summary" => {
                let value = match inline_value {
                    Some(value) => value,
                    None => args.next().ok_or_else(|| format!("{} requires a value", name))?,
                };
                match name.as_str() {
                    "--cwd" => options.cwd = Some(value),
                    "--target" => options.target = Some(value),
                    "--mode" => options.mode = Some(parse_mode(&value)?),
                    "--agent" => options.agent = Some(parse_agent(&value)?),
                    "--title" => options.title = Some(value),
                    "--summary" => options.summary = Some(value),
                    _ => options.message = Some(value),
                }
            }
            _ if !arg.starts_with('-') && options.cwd.is_none() => options.cwd = Some(arg),
            _ => return Err(format!("Unknown argument: {}", arg)),
        }
    }
    Ok(options)
}

fn parse_mode(value: &str) -> Result<TabMode, String> {
    match value {
        "chat" => Ok(TabMode::Chat),
        "terminal" => Ok(TabMode::Terminal),
        _ => Err(format!("--mode must be chat or terminal: {}", value)),
    }
}

fn parse_agent(value: &str) -> Result<Agent, String> {
    match value {
        "claude" => Ok(Agent::Claude),
        "codex" => Ok(Agent::Codex),
        "opencode" => Ok(Agent::OpenCode),
        "shell" => Ok(Agent::Shell),
        _ => Err(format!("--agent must be claude, codex, opencode or shell: {}", value)),
    }
}

// 開くタブを決める。タブを開かない指定なら None。
// targets は config.yaml の targets (ローカルを含まない)。設定を読めなくてもローカルは開けるよう、
// ローカル以外を指定された時だけ読む
pub fn resolve_request(
    options: &Options,
    targets: impl FnOnce() -> Result<Vec<Target>, String>,
) -> Result<Option<TabRequest>, String> {
    // cron などから使うので、送るものが無いまま空のタブを開いて成功したことにしない
    if options.submit && options.message.as_deref().unwrap_or_default().trim().is_empty() {
        return Err("--submit requires a message (--preset-message or standard input)".to_string());
    }
    if !options.opens_tab() {
        return Ok(None);
    }
    let target_name = options.target.clone().unwrap_or_else(|| target::LOCAL_TARGET.to_string());
    let mode = options.mode.unwrap_or(TabMode::Chat);
    let agent = options.agent.unwrap_or(Agent::Claude);

    if matches!(mode, TabMode::Chat) && agent == Agent::Shell {
        return Err("--agent shell can be used only with --mode terminal".to_string());
    }
    if options.submit && !matches!(mode, TabMode::Chat) {
        return Err("--submit can be used only with --mode chat".to_string());
    }
    if target_name != target::LOCAL_TARGET && options.cwd.is_some() {
        return Err("DIRECTORY is supported only for --target local; configure workingDirectory for remote targets".to_string());
    }
    if target_name != target::LOCAL_TARGET {
        let found = targets()?
            .into_iter()
            .find(|t| t.name == target_name)
            .ok_or_else(|| format!("Target \"{}\" is not defined in config.yaml", target_name))?;
        found.check_agent(agent)?;
    }
    let cwd = options
        .cwd
        .as_ref()
        .map(|cwd| {
            let path = PathBuf::from(target::expand_home(cwd));
            let path = path.canonicalize().map(target::plain_path).map_err(|e| format!("Invalid working directory {}: {}", cwd, e))?;
            if !path.is_dir() {
                return Err(format!("Not a directory: {}", cwd));
            }
            Ok(path.to_string_lossy().into_owned())
        })
        .transpose()?;
    Ok(Some(TabRequest {
        target: target_name,
        mode,
        agent,
        message: options.message.clone(),
        submit: options.submit,
        notify: options.notify,
        cwd,
        title: non_blank(&options.title),
        summary: non_blank(&options.summary),
    }))
}

// スクリプトが空の変数を渡した時 (--title "$NAME") は、指定が無いものとして扱う
fn non_blank(value: &Option<String>) -> Option<String> {
    value.clone().filter(|text| !text.trim().is_empty())
}

fn configured_targets() -> Result<Vec<Target>, String> {
    crate::load_config().and_then(|config| target::build_targets(&config.targets))
}

// 起動したインスタンスが受け取った引数 (自分の起動時の引数、または 2 つ目のプロセスから渡されたもの)
// からタブの要求を作る。クライアントが検証済みのはずなので、ここでの失敗はログに出して捨てる
pub fn request_from_args(args: Vec<String>, caller_cwd: Option<&str>) -> Option<TabRequest> {
    let resolved = parse_args(args).and_then(|mut options| {
        if options.target.as_deref().unwrap_or(target::LOCAL_TARGET) == target::LOCAL_TARGET {
            if let (Some(cwd), Some(base)) = (&options.cwd, caller_cwd) {
                let path = PathBuf::from(target::expand_home(cwd));
                options.cwd = Some(Path::new(base).join(path).to_string_lossy().into_owned());
            }
        }
        resolve_request(&options, configured_targets)
    });
    resolved.unwrap_or_else(|e| {
        eprintln!("Ignored command line arguments: {}", e);
        None
    })
}

pub fn push_request(app: &AppHandle, request: TabRequest) {
    let notification = request.notify.then(|| notify::notification_text(&request));
    app.state::<CliState>().pending.lock().unwrap().push(request);
    // 要求を積んでから出す (通知の不調でタブを失わない)
    if let Some((title, body)) = notification {
        notify::show(app, &title, &body);
    }
}

// 2 つ目のプロセスが起動された時 (single-instance のコールバック)
pub fn handle_second_instance(app: &AppHandle, args: Vec<String>, cwd: &str) {
    if let Some(request) = request_from_args(args.into_iter().skip(1).collect(), Some(cwd)) {
        push_request(app, request);
        let _ = app.emit("cli_request", ());
    }
    // 閉じるボタンや Cmd+W で隠したアプリも出す
    #[cfg(target_os = "macos")]
    let _ = app.show();
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

#[tauri::command]
pub fn take_cli_requests(state: tauri::State<'_, CliState>) -> Vec<TabRequest> {
    std::mem::take(&mut *state.pending.lock().unwrap())
}

// /usr/local/bin の symlink のように、symlink 経由で実行された時はコマンドラインから使われている。
// .app の実行ファイルをそのまま動かすと GUI がターミナルにぶら下がる (閉じると落ちる) ので、
// その時は引数を整えて LaunchServices (open) に起動させる
pub fn invoked_via_symlink() -> bool {
    std::env::current_exe()
        .and_then(|path| path.symlink_metadata())
        .map(|metadata| metadata.file_type().is_symlink())
        .unwrap_or(false)
}

/// True when the command line asks for `--license`. Checked at the very start of `run()`, before the
/// GUI starts or standard input is read, whether or not the binary was started through the symlink.
/// A command line that does not parse is left to the usual path (which reports the error).
pub fn license_requested<I: IntoIterator<Item = String>>(args: I) -> bool {
    parse_args(args)
        .map(|options| options.license)
        .unwrap_or(false)
}

/// Prints Beckwell's license and the third-party notices to stdout and returns the exit code.
/// A closed pipe (`beckwell --license | head`) is not an error.
pub fn print_license() -> i32 {
    use std::io::Write;
    let mut stdout = std::io::stdout().lock();
    match stdout
        .write_all(crate::notices::license_text().as_bytes())
        .and_then(|()| stdout.flush())
    {
        Ok(()) => 0,
        Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => 0,
        Err(e) => {
            eprintln!("beckwell: {}", e);
            1
        }
    }
}

// 終了コードを返す
pub fn run_client() -> i32 {
    match client_main() {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("beckwell: {}", e);
            2
        }
    }
}

fn client_main() -> Result<(), String> {
    let mut options = parse_args(std::env::args().skip(1))?;
    if options.help {
        println!("{}", USAGE);
        return Ok(());
    }
    // 起動済みのインスタンスには引数しか渡らないので、標準入力はここで読んで引数にする
    if options.reads_stdin() && stdin_is_pipe_or_file() {
        let mut text = String::new();
        std::io::stdin()
            .read_to_string(&mut text)
            .map_err(|e| format!("Failed to read standard input: {}", e))?;
        let text = text.trim_end_matches(['\n', '\r']);
        if !text.trim().is_empty() {
            options.message = Some(text.to_string());
        }
    }
    if !options.opens_tab() && options.has_tab_spec() {
        eprintln!("beckwell: --target / --mode / --agent / --title / --summary / --notify are ignored without --preset-message, --new-tab or DIRECTORY");
    }

    let request = resolve_request(&options, configured_targets)?;
    launch_app(&request.map(|r| request_args(&r)).unwrap_or_default())
}

// 端末やソケットの標準入力は読まない。ほかのプログラムから起動されると、閉じられないソケットが
// 標準入力に付いていることがあり、読むと終わらない
#[cfg(unix)]
fn stdin_is_pipe_or_file() -> bool {
    use std::os::fd::AsFd;
    use std::os::unix::fs::FileTypeExt;
    let Ok(fd) = std::io::stdin().as_fd().try_clone_to_owned() else {
        return false;
    };
    std::fs::File::from(fd)
        .metadata()
        .map(|metadata| metadata.file_type().is_fifo() || metadata.file_type().is_file())
        .unwrap_or(false)
}

#[cfg(not(unix))]
fn stdin_is_pipe_or_file() -> bool {
    false
}

// 検証済みの要求を、起動するアプリに渡す引数にする。値は `=` でつなぐ (- で始まるメッセージを値として読ませるため)
fn request_args(request: &TabRequest) -> Vec<String> {
    let mut args = vec![
        "--new-tab".to_string(),
        format!("--target={}", request.target),
        format!("--mode={}", mode_name(request.mode)),
        format!("--agent={}", agent_name(request.agent)),
    ];
    if request.submit {
        args.push("--submit".to_string());
    }
    if request.notify {
        args.push("--notify".to_string());
    }
    if let Some(cwd) = &request.cwd {
        args.push(format!("--cwd={}", cwd));
    }
    if let Some(title) = &request.title {
        args.push(format!("--title={}", title));
    }
    if let Some(summary) = &request.summary {
        args.push(format!("--summary={}", summary));
    }
    if let Some(message) = &request.message {
        args.push(format!("--preset-message={}", message));
    }
    args
}

fn mode_name(mode: TabMode) -> &'static str {
    match mode {
        TabMode::Chat => "chat",
        TabMode::Terminal => "terminal",
    }
}

pub fn agent_name(agent: Agent) -> &'static str {
    match agent {
        Agent::Claude => "claude",
        Agent::Codex => "codex",
        Agent::OpenCode => "opencode",
        Agent::Shell => "shell",
    }
}

fn launch_app(args: &[String]) -> Result<(), String> {
    let executable = std::env::current_exe()
        .and_then(|path| path.canonicalize())
        .map_err(|e| format!("Failed to locate the application: {}", e))?;

    let Some(bundle) = app_bundle(&executable) else {
        // 開発中のビルド (.app の外)。起動済みなら single-instance が引数を渡して終わる
        Command::new(&executable)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("Failed to start {}: {}", executable.display(), e))?;
        return Ok(());
    };

    let mut command = Command::new("/usr/bin/open");
    // 引数を渡す時は -n で新しいプロセスを起動させる。起動済みのアプリに open は引数を渡さず、
    // 前面に出すだけなので。新しいプロセスは single-instance が引数を渡して終わる
    if !args.is_empty() {
        command.arg("-n");
    }
    command.arg(bundle);
    if !args.is_empty() {
        command.arg("--args").args(args);
    }
    // メッセージも名前も要約も引数で渡すので、引数の長さの上限 (macOS は 1MB) を超えると起動できない
    let status = command.status().map_err(|e| match e.kind() {
        std::io::ErrorKind::ArgumentListTooLong => "The message, title and summary are too long (about 1 MB in total at most)".to_string(),
        _ => format!("Failed to run open: {}", e),
    })?;
    if !status.success() {
        return Err(format!("open exited with {}", status));
    }
    Ok(())
}

// <名前>.app/Contents/MacOS/<実行ファイル> の <名前>.app
fn app_bundle(executable: &Path) -> Option<PathBuf> {
    let macos = executable.parent()?;
    let contents = macos.parent()?;
    let bundle = contents.parent()?;
    let is_bundle = macos.file_name()? == "MacOS"
        && contents.file_name()? == "Contents"
        && bundle.extension()? == "app";
    is_bundle.then(|| bundle.to_path_buf())
}

// メニューの Install beckwell CLI。/usr/local/bin は root の持ち物のことが多いので、
// 書けなければ管理者のパスワードを尋ねて作る
pub fn install_cli() -> Result<String, String> {
    let executable = std::env::current_exe()
        .and_then(|path| path.canonicalize())
        .map_err(|e| format!("Failed to locate the application: {}", e))?;
    let link = Path::new(CLI_LINK_PATH);
    // 別のものを上書きしない (symlink なら、以前に作ったものとして張り替える)
    if let Ok(metadata) = link.symlink_metadata() {
        if !metadata.file_type().is_symlink() {
            return Err(format!("{} already exists and is not a symlink.", CLI_LINK_PATH));
        }
    }

    let script = install_script(&executable);
    let as_user = Command::new("/bin/sh")
        .arg("-c")
        .arg(&script)
        .stderr(Stdio::null())
        .status()
        .map_err(|e| format!("Failed to run sh: {}", e))?;
    if !as_user.success() {
        let output = Command::new("/usr/bin/osascript")
            .arg("-e")
            .arg(format!(
                "do shell script \"{}\" with administrator privileges",
                applescript_escape(&script)
            ))
            .output()
            .map_err(|e| format!("Failed to run osascript: {}", e))?;
        if !output.status.success() {
            return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
        }
    }
    Ok(format!("{} -> {}", CLI_LINK_PATH, executable.display()))
}

fn install_script(executable: &Path) -> String {
    let directory = Path::new(CLI_LINK_PATH).parent().unwrap().to_string_lossy().to_string();
    format!(
        "mkdir -p {} && ln -sfn {} {}",
        target::sh_quote(&directory),
        target::sh_quote(&executable.to_string_lossy()),
        target::sh_quote(CLI_LINK_PATH)
    )
}

fn applescript_escape(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::target::{Connection, KubernetesConfig};

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|v| v.to_string()).collect()
    }

    fn york(agents: Vec<Agent>) -> Target {
        Target {
            name: "york".to_string(),
            connection: Connection::Kubernetes(KubernetesConfig {
                kubeconfig: None,
                context: None,
                namespace: None,
                deployment: "dep".to_string(),
                container: None,
            }),
            working_directory: None,
            agents,
            skip_permissions: false,
            forward_agent: false,
            avatar: None,
            op_bridge: None,
        }
    }

    #[test]
    fn parse_args_accepts_short_long_and_inline_values() {
        // Arrange
        let input = args(&["-p", "hello", "--target=york", "--mode", "terminal", "--agent=codex", "-t"]);

        // Act
        let options = parse_args(input).unwrap();

        // Assert
        assert_eq!(
            options,
            Options {
                help: false,
                license: false,
                new_tab: true,
                submit: false,
                notify: false,
                message: Some("hello".to_string()),
                cwd: None,
                target: Some("york".to_string()),
                mode: Some(TabMode::Terminal),
                agent: Some(Agent::Codex),
                title: None,
                summary: None,
            }
        );
    }

    #[test]
    fn parse_args_keeps_message_text_as_is() {
        // Arrange: `=` を含む値、- で始まる値、改行を含む値
        let input = args(&["--preset-message=a=b\n--target=x", "-p", "-t"]);

        // Act
        let options = parse_args(input).unwrap();

        // Assert: 後の -p の値として "-t" が読まれ、--new-tab にはならない
        assert_eq!(options.message.as_deref(), Some("-t"));
        assert!(!options.new_tab);
        assert_eq!(options.target, None);
    }

    #[test]
    fn parse_args_rejects_unknown_and_missing_values() {
        assert!(parse_args(args(&["--unknown"])).is_err());
        assert!(parse_args(args(&["-p"])).is_err());
        assert!(parse_args(args(&["--mode=window"])).is_err());
        assert!(parse_args(args(&["--submit=false", "-p", "hi"])).is_err());
        assert!(parse_args(args(&["--notify=false", "-t"])).is_err());
        assert!(parse_args(args(&["--agent", "gemini"])).is_err());
    }

    #[test]
    fn parse_args_reads_license_flag_without_a_value() {
        // Act
        let options = parse_args(args(&["--license"])).unwrap();

        // Assert
        assert!(options.license);
        assert!(!options.opens_tab());
        assert!(parse_args(args(&["--license=yes"])).is_err());
    }

    #[test]
    fn license_requested_only_for_a_valid_command_line_with_license() {
        assert!(license_requested(args(&["--license"])));
        assert!(license_requested(args(&["-t", "--license"])));
        assert!(!license_requested(args(&[])));
        assert!(!license_requested(args(&["-t"])));
        // The value of --preset-message is text, not a flag
        assert!(!license_requested(args(&["-p", "--license"])));
        assert!(!license_requested(args(&["--license", "--unknown"])));
    }

    #[test]
    fn resolve_request_opens_no_tab_without_message_or_new_tab() {
        // Arrange
        let options = parse_args(args(&["--target", "york", "--mode", "terminal"])).unwrap();

        // Act
        let request = resolve_request(&options, || Ok(vec![york(vec![Agent::Claude])])).unwrap();

        // Assert
        assert_eq!(request, None);
    }

    #[test]
    fn resolve_request_defaults_to_local_claude_chat() {
        // Arrange: 設定が読めなくても、ローカルは開ける
        let options = parse_args(args(&["-t"])).unwrap();

        // Act
        let request = resolve_request(&options, || Err("broken config.yaml".to_string())).unwrap();

        // Assert
        assert_eq!(
            request,
            Some(TabRequest {
                target: "local".to_string(),
                mode: TabMode::Chat,
                agent: Agent::Claude,
                message: None,
                submit: false,
                notify: false,
                cwd: None,
                title: None,
                summary: None,
            })
        );
    }

    #[test]
    fn resolve_request_rejects_unavailable_combinations() {
        let resolve = |values: &[&str]| {
            resolve_request(&parse_args(args(values)).unwrap(), || Ok(vec![york(vec![Agent::Claude])]))
        };

        assert!(resolve(&["-t", "--target", "nowhere"]).is_err());
        assert!(resolve(&["-t", "--target", "york", "--agent", "codex"]).is_err());
        assert!(resolve(&["-t", "--agent", "shell"]).is_err());
        assert!(resolve(&["-t", "--target", "york", "--mode", "terminal", "--agent", "shell"]).is_ok());
        assert!(resolve(&["-p", "hi", "--target", "york"]).is_ok());
        assert!(resolve(&["--new-tab", ".", "--target", "york"]).is_err());
        // 設定が読めない時、ローカル以外はその理由で失敗する
        let broken = resolve_request(&parse_args(args(&["-t", "--target", "york"])).unwrap(), || {
            Err("broken config.yaml".to_string())
        });
        assert_eq!(broken, Err("broken config.yaml".to_string()));
    }

    #[test]
    fn request_args_round_trip_through_parse_args() {
        // Arrange: 起動するアプリに渡す引数は、受け取った側で同じ要求に戻る
        let request = TabRequest {
            target: "york".to_string(),
            mode: TabMode::Terminal,
            agent: Agent::Shell,
            message: Some("--agent=codex\nline 2 = x".to_string()),
            submit: false,
            notify: true,
            cwd: None,
            title: Some("--mode=chat = daily".to_string()),
            summary: Some("-t\nline 2".to_string()),
        };

        // Act
        let options = parse_args(request_args(&request)).unwrap();
        let resolved = resolve_request(&options, || Ok(vec![york(vec![Agent::Claude])])).unwrap();

        // Assert
        assert_eq!(resolved, Some(request));
    }

    #[test]
    fn submit_survives_the_round_trip_to_the_app() {
        // Arrange
        let options = parse_args(args(&["-s", "-p", "run the daily task", "--agent", "codex"])).unwrap();

        // Act: クライアントが作った引数を、起動したアプリが読み直す
        let request = resolve_request(&options, || Ok(vec![])).unwrap().unwrap();
        let forwarded = parse_args(request_args(&request)).unwrap();
        let received = resolve_request(&forwarded, || Ok(vec![])).unwrap().unwrap();

        // Assert
        assert!(received.submit);
        assert_eq!(received.message.as_deref(), Some("run the daily task"));
        assert_eq!(received.agent, Agent::Codex);
    }

    #[test]
    fn submit_is_rejected_without_a_message_or_outside_chat() {
        let resolve = |values: &[&str]| resolve_request(&parse_args(args(values)).unwrap(), || Ok(vec![]));

        assert!(resolve(&["--submit"]).is_err());
        assert!(resolve(&["--submit", "-t"]).is_err());
        assert!(resolve(&["--submit", "-p", " \n"]).is_err());
        assert!(resolve(&["--submit", "-p", "ls", "--mode", "terminal", "--agent", "shell"]).is_err());
    }

    #[test]
    fn submit_still_reads_the_message_from_stdin() {
        assert!(parse_args(args(&["--submit"])).unwrap().reads_stdin());
        assert!(parse_args(args(&["--submit", "."])).unwrap().reads_stdin());
    }

    #[test]
    fn title_and_summary_reach_the_tab_request() {
        // Arrange: 値は 1 つ後ろの引数でも `=` の後ろでも渡せる。- で始まる値も値として読む
        let options = parse_args(args(&["-t", "--title", "-daily-", "--summary=Runs the daily report"])).unwrap();

        // Act
        let request = resolve_request(&options, || Ok(vec![])).unwrap().unwrap();

        // Assert
        assert_eq!(request.title.as_deref(), Some("-daily-"));
        assert_eq!(request.summary.as_deref(), Some("Runs the daily report"));
    }

    #[test]
    fn blank_title_and_summary_count_as_not_given() {
        // Arrange
        let options = parse_args(args(&["-t", "--title", " \n", "--summary="])).unwrap();

        // Act
        let request = resolve_request(&options, || Ok(vec![])).unwrap().unwrap();

        // Assert
        assert_eq!(request.title, None);
        assert_eq!(request.summary, None);
    }

    #[test]
    fn title_and_summary_alone_open_no_tab() {
        // Arrange: --target などと同じく、タブを開く指定 (-t / -p / DIRECTORY) が要る
        let options = parse_args(args(&["--title", "daily", "--summary", "report"])).unwrap();

        // Act
        let request = resolve_request(&options, || Ok(vec![])).unwrap();

        // Assert
        assert_eq!(request, None);
        assert!(parse_args(args(&["--title", "daily"])).unwrap().has_tab_spec());
        assert!(parse_args(args(&["--summary", "report"])).unwrap().has_tab_spec());
        assert!(parse_args(args(&["--title"])).is_err());
    }

    #[test]
    fn notify_is_off_by_default_and_opens_no_tab_by_itself() {
        // Arrange
        let resolve = |values: &[&str]| resolve_request(&parse_args(args(values)).unwrap(), || Ok(vec![])).unwrap();

        // Act & Assert
        assert!(!resolve(&["-t"]).unwrap().notify);
        assert!(resolve(&["-t", "--notify"]).unwrap().notify);
        assert_eq!(resolve(&["--notify"]), None);
        assert!(parse_args(args(&["--notify"])).unwrap().has_tab_spec());
        // 標準入力のメッセージと組み合わせられる
        assert!(parse_args(args(&["--notify", "--submit"])).unwrap().reads_stdin());
    }

    #[test]
    fn new_tab_resolves_dot_to_callers_directory() {
        let options = parse_args(args(&["--new-tab", "."])).unwrap();
        let request = resolve_request(&options, || Ok(vec![])).unwrap().unwrap();
        let expected = target::plain_path(std::env::current_dir().unwrap().canonicalize().unwrap());
        assert_eq!(request.cwd.as_deref(), expected.to_str());
        let forwarded = parse_args(request_args(&request)).unwrap();
        assert_eq!(resolve_request(&forwarded, || Ok(vec![])).unwrap(), Some(request));
    }

    #[test]
    fn directory_without_new_tab_opens_a_tab() {
        let options = parse_args(args(&["."])).unwrap();
        let request = resolve_request(&options, || Ok(vec![])).unwrap().unwrap();
        let expected = target::plain_path(std::env::current_dir().unwrap().canonicalize().unwrap());
        assert_eq!(request.cwd.as_deref(), expected.to_str());
        assert_eq!(request.message, None);
        assert!(options.reads_stdin());
    }

    #[test]
    fn second_instance_resolves_relative_path_from_caller() {
        // Arrange: アプリと呼び出し元の cwd が違う
        let base = target::plain_path(std::env::temp_dir().canonicalize().unwrap());

        // Act
        let request = request_from_args(args(&["--new-tab", "."]), base.to_str()).unwrap();

        // Assert
        assert_eq!(request.cwd.as_deref(), base.to_str());
    }

    #[test]
    fn new_tab_rejects_missing_directory_and_multiple_paths() {
        assert!(parse_args(args(&["--new-tab", ".", "."])).is_err());
        assert!(parse_args(args(&[".", "."])).is_err());
        let options = parse_args(args(&["--new-tab", "/beckwell-missing-directory"])).unwrap();
        assert!(resolve_request(&options, || Ok(vec![])).is_err());
        let options = parse_args(args(&["--new-tab", "Cargo.toml"])).unwrap();
        assert!(resolve_request(&options, || Ok(vec![])).is_err());
    }

    #[test]
    fn app_bundle_finds_the_enclosing_app() {
        assert_eq!(
            app_bundle(Path::new("/Applications/Beckwell.app/Contents/MacOS/beckwell")),
            Some(PathBuf::from("/Applications/Beckwell.app"))
        );
        assert_eq!(app_bundle(Path::new("/repo/src-tauri/target/debug/beckwell")), None);
    }

    #[test]
    fn install_script_quotes_paths_for_applescript_and_sh() {
        // Arrange: パスに空白と引用符がある
        let executable = Path::new("/Applications/My \"Agent\" Chat's.app/Contents/MacOS/beckwell");

        // Act
        let script = install_script(executable);
        let escaped = applescript_escape(&script);

        // Assert: AppleScript の文字列の中で、" と \ がそのまま終端や逃がしとして読まれない
        assert_eq!(
            script,
            "mkdir -p '/usr/local/bin' && ln -sfn '/Applications/My \"Agent\" Chat'\\''s.app/Contents/MacOS/beckwell' '/usr/local/bin/beckwell'"
        );
        assert!(!escaped.replace("\\\\", "").replace("\\\"", "").contains(['"', '\\']));
    }
}
