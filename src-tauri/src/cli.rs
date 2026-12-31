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
DIRECTORY opens an ordinary tab in that working directory (a new Claude or Codex chat
without it is a project tab). The path is relative to the caller for the local target,
and an absolute path on the target for the others.

Options:
  -p, --preset-message <TEXT>  Open a new tab with TEXT in the message input
  -s, --submit                 Send the message right away instead of leaving it in
                               the input (chat only; needs a message)
  -t, --new-tab                Open a new tab with an empty message input
      --target <NAME>          Target of the new tab (default: local)
      --mode <chat|terminal>   Screen of the new tab (default: chat)
      --agent <claude|codex|opencode|shell>
                               What the new tab starts (default: claude)
      --resume <SESSION_ID>    Continue a past session of the agent (chat only; claude or
                               codex). DIRECTORY must be the one the session was started in
      --from-top               With --resume: load the whole conversation and show it from
                               the beginning, not the last message (not with --submit)
      --ask-permissions        Ask before the agent changes anything, also on a target
                               with skipPermissions (chat only; claude or codex)
      --title <TEXT>           Name of the new tab (kept until you rename the tab)
      --summary <TEXT>         Summary of the new tab (kept; the generated summary
                               does not replace it)
      --notify                 Show an OS notification with the title and the summary
                               when the tab opens
      --license                Print Beckwell's license and the third-party notices
  -h, --help                   Show this help

If standard input is a pipe or a file and neither --preset-message nor
--new-tab is given, its contents are used as the preset message (also with DIRECTORY).
--target / --mode / --agent / --ask-permissions / --title / --summary / --notify are
ignored unless a new tab is opened.";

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
    pub resume: Option<String>,
    pub from_top: bool,
    pub ask_permissions: bool,
    pub title: Option<String>,
    pub summary: Option<String>,
}

impl Options {
    fn opens_tab(&self) -> bool {
        self.new_tab || self.message.is_some() || self.cwd.is_some() || self.resume.is_some()
    }

    fn reads_stdin(&self) -> bool {
        !self.new_tab && self.message.is_none()
    }

    fn has_tab_spec(&self) -> bool {
        self.target.is_some() || self.mode.is_some() || self.agent.is_some() || self.ask_permissions || self.title.is_some() || self.summary.is_some() || self.notify
    }
}

// A tab for the frontend to open. message is the text to put in the input box (with submit, the
// text to send as soon as the agent is ready). title / summary are the name and summary fixed to
// the tab (making them one line and cutting at the limit is the frontend's job: tab-bar.ts)
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TabRequest {
    pub target: String,
    pub mode: TabMode,
    pub agent: Agent,
    pub message: Option<String>,
    pub submit: bool,
    // Only Rust shows the notification; the frontend doesn't use it
    #[serde(skip)]
    pub notify: bool,
    pub cwd: Option<String>,
    // Open a project tab: a new chat for which no directory was given
    pub project: bool,
    // ID of the past session to continue
    pub resume: Option<String>,
    // Show all of that session's conversation, from the beginning
    pub from_top: bool,
    // Ask for permissions even if the target has skipPermissions
    pub ask_permissions: bool,
    pub title: Option<String>,
    pub summary: Option<String>,
}

// Requests that arrived before the frontend received them (the startup arguments, and arguments
// passed to the already running instance)
#[derive(Default)]
pub struct CliState {
    pending: Mutex<Vec<TabRequest>>,
}

// args doesn't include argv[0]
pub fn parse_args<I: IntoIterator<Item = String>>(args: I) -> Result<Options, String> {
    let mut options = Options::default();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let (name, inline_value) = match arg.split_once('=') {
            Some((name, value)) if name.starts_with("--") => (name.to_string(), Some(value.to_string())),
            _ => (arg.clone(), None),
        };
        // Don't read --submit=false as "send"
        if inline_value.is_some() && matches!(name.as_str(), "--help" | "--license" | "--new-tab" | "--submit" | "--notify" | "--ask-permissions" | "--from-top") {
            return Err(format!("{} does not take a value", name));
        }
        match name.as_str() {
            "-h" | "--help" => options.help = true,
            "--license" => options.license = true,
            "-t" | "--new-tab" => options.new_tab = true,
            "-s" | "--submit" => options.submit = true,
            "--notify" => options.notify = true,
            "--ask-permissions" => options.ask_permissions = true,
            "--from-top" => options.from_top = true,
            "-p" | "--preset-message" | "--target" | "--mode" | "--agent" | "--cwd" | "--resume" | "--title" | "--summary" => {
                let value = match inline_value {
                    Some(value) => value,
                    None => args.next().ok_or_else(|| format!("{} requires a value", name))?,
                };
                match name.as_str() {
                    "--cwd" => options.cwd = Some(value),
                    "--resume" => options.resume = Some(value),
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

// Decides the tab to open. None if told not to open a tab. targets are the targets in config.yaml
// (not including local). So that local can open even if the config can't be read, it is read only
// when something other than local is specified
pub fn resolve_request(
    options: &Options,
    targets: impl FnOnce() -> Result<Vec<Target>, String>,
) -> Result<Option<TabRequest>, String> {
    // Used from cron and the like, so don't open an empty tab with nothing to send and call it a
    // success
    if options.submit && options.message.as_deref().unwrap_or_default().trim().is_empty() {
        return Err("--submit requires a message (--preset-message or standard input)".to_string());
    }
    if options.from_top && options.resume.is_none() {
        return Err("--from-top requires --resume".to_string());
    }
    // Sending goes to the end of the conversation, to show the reply
    if options.from_top && options.submit {
        return Err("--from-top cannot be used with --submit".to_string());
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
    let agent_chat = matches!(mode, TabMode::Chat) && matches!(agent, Agent::Claude | Agent::Codex);
    if options.ask_permissions && !agent_chat {
        return Err("--ask-permissions can be used only with --mode chat and --agent claude or codex".to_string());
    }
    if let Some(session_id) = &options.resume {
        if !agent_chat {
            return Err("--resume can be used only with --mode chat and --agent claude or codex".to_string());
        }
        crate::claude_sessions::check_session_id(session_id)?;
    }
    // The same as the new tab screen. The frontend's projectUnavailable has the reasons
    let mut project = agent_chat && options.resume.is_none() && options.cwd.is_none();
    if target_name != target::LOCAL_TARGET {
        let found = targets()?
            .into_iter()
            .find(|t| t.name == target_name)
            .ok_or_else(|| format!("Target \"{}\" is not defined in config.yaml", target_name))?;
        found.check_agent(agent)?;
        project &= !matches!(found.connection, target::Connection::Kubernetes(_));
    }
    let cwd = options
        .cwd
        .as_ref()
        .map(|cwd| {
            // Only the target knows its directories. A relative path has nothing to be relative to
            if target_name != target::LOCAL_TARGET {
                if !cwd.starts_with('/') || cwd.chars().any(char::is_control) {
                    return Err(format!("DIRECTORY must be an absolute path on the target {}: {}", target_name, cwd));
                }
                return Ok(cwd.clone());
            }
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
        project,
        resume: options.resume.clone(),
        from_top: options.from_top,
        ask_permissions: options.ask_permissions,
        title: non_blank(&options.title),
        summary: non_blank(&options.summary),
    }))
}

// When a script passes an empty variable (--title "$NAME"), treat it as not specified
fn non_blank(value: &Option<String>) -> Option<String> {
    value.clone().filter(|text| !text.trim().is_empty())
}

fn configured_targets() -> Result<Vec<Target>, String> {
    crate::load_config().and_then(|config| target::build_targets(&config.targets))
}

// Builds tab requests from the arguments the running instance received (its own startup arguments,
// or ones passed from a second process). The client should have validated them already, so failures
// here are logged and dropped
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
    // Queue the request before showing it (so a notification problem doesn't lose the tab)
    if let Some((title, body)) = notification {
        notify::show(app, &title, &body, None);
    }
}

// When a second process is started (the single-instance callback)
pub fn handle_second_instance(app: &AppHandle, args: Vec<String>, cwd: &str) {
    if let Some(request) = request_from_args(args.into_iter().skip(1).collect(), Some(cwd)) {
        push_request(app, request);
        let _ = app.emit("cli_request", ());
    }
    // Also show an app hidden with the close button or Cmd+W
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

// When run through a symlink, such as one in /usr/local/bin, it is being used from the command
// line. Running the .app's executable directly leaves the GUI hanging off the terminal (closing it
// kills the app), so in that case arrange the arguments and have LaunchServices (open) start it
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

// Returns the exit code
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
    // The running instance only receives arguments, so standard input is read here and turned into
    // arguments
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
        eprintln!("beckwell: --target / --mode / --agent / --ask-permissions / --title / --summary / --notify are ignored without --preset-message, --new-tab, --resume or DIRECTORY");
    }

    let request = resolve_request(&options, configured_targets)?;
    launch_app(&request.map(|r| request_args(&r)).unwrap_or_default())
}

// Standard input from a terminal or socket is not read. When started from another program, a socket
// that is never closed may be attached to standard input, and reading it never ends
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

// Turns a validated request into arguments for the app being started. Values are joined with `=`
// (so a message starting with - is read as a value)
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
    if request.ask_permissions {
        args.push("--ask-permissions".to_string());
    }
    if let Some(session_id) = &request.resume {
        args.push(format!("--resume={}", session_id));
    }
    if request.from_top {
        args.push("--from-top".to_string());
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
        // A development build (outside a .app). If already running, single-instance passes the
        // arguments and it ends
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
    // When passing arguments, start a new process with -n. open doesn't pass arguments to an
    // already running app and only brings it to the front. The new process ends after
    // single-instance passes the arguments
    if !args.is_empty() {
        command.arg("-n");
    }
    command.arg(bundle);
    if !args.is_empty() {
        command.arg("--args").args(args);
    }
    // The message, name and summary are all passed as arguments, so it can't start if they exceed
    // the argument length limit (1MB on macOS)
    let status = command.status().map_err(|e| match e.kind() {
        std::io::ErrorKind::ArgumentListTooLong => "The message, title and summary are too long (about 1 MB in total at most)".to_string(),
        _ => format!("Failed to run open: {}", e),
    })?;
    if !status.success() {
        return Err(format!("open exited with {}", status));
    }
    Ok(())
}

// The <name>.app in <name>.app/Contents/MacOS/<executable>
pub fn app_bundle(executable: &Path) -> Option<PathBuf> {
    let macos = executable.parent()?;
    let contents = macos.parent()?;
    let bundle = contents.parent()?;
    let is_bundle = macos.file_name()? == "MacOS"
        && contents.file_name()? == "Contents"
        && bundle.extension()? == "app";
    is_bundle.then(|| bundle.to_path_buf())
}

// Install beckwell CLI in the menu. /usr/local/bin is often owned by root, so if it isn't writable,
// ask for the administrator password and create it
pub fn install_cli() -> Result<String, String> {
    let executable = std::env::current_exe()
        .and_then(|path| path.canonicalize())
        .map_err(|e| format!("Failed to locate the application: {}", e))?;
    let link = Path::new(CLI_LINK_PATH);
    // Don't overwrite something else (if it is a symlink, treat it as one we made before and
    // replace it)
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
            agent_commands: Default::default(),
            agent_commands_error: None,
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
                resume: None,
                ask_permissions: false,
                from_top: false,
                title: None,
                summary: None,
            }
        );
    }

    #[test]
    fn parse_args_keeps_message_text_as_is() {
        // Arrange: a value containing `=`, a value starting with -, a value containing a newline
        let input = args(&["--preset-message=a=b\n--target=x", "-p", "-t"]);

        // Act
        let options = parse_args(input).unwrap();

        // Assert: "-t" is read as the value of the later -p and doesn't become --new-tab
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
        // Arrange: local can open even if the config can't be read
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
                project: true,
                resume: None,
                ask_permissions: false,
                from_top: false,
                title: None,
                summary: None,
            })
        );
    }

    #[test]
    fn a_new_chat_without_a_directory_is_a_project_tab() {
        let project = |values: &[&str]| {
            let nereid = Target { name: "nereid".to_string(), connection: Connection::Ssh("nereid".to_string()), ..york(vec![Agent::Claude, Agent::Codex]) };
            resolve_request(&parse_args(args(values)).unwrap(), || Ok(vec![york(vec![Agent::Claude]), nereid])).unwrap().unwrap().project
        };

        assert!(project(&["-p", "hi"]));
        assert!(project(&["-t", "--agent", "codex", "--target", "nereid", "--ask-permissions"]));
        assert!(!project(&["-p", "hi", "."]));
        assert!(!project(&["--resume", "abc"]));
        assert!(!project(&["-t", "--mode", "terminal"]));
        assert!(!project(&["-t", "--agent", "opencode"]));
        assert!(!project(&["-t", "--target", "york"]));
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
        // When the config can't be read, anything other than local fails for that reason
        let broken = resolve_request(&parse_args(args(&["-t", "--target", "york"])).unwrap(), || {
            Err("broken config.yaml".to_string())
        });
        assert_eq!(broken, Err("broken config.yaml".to_string()));
    }

    #[test]
    fn request_args_round_trip_through_parse_args() {
        // Arrange: the arguments passed to the app being started turn back into the same request on
        // the receiving side
        let request = TabRequest {
            target: "york".to_string(),
            mode: TabMode::Terminal,
            agent: Agent::Shell,
            message: Some("--agent=codex\nline 2 = x".to_string()),
            submit: false,
            notify: true,
            cwd: None,
            project: false,
            resume: None,
            ask_permissions: false,
            from_top: false,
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
    fn resume_opens_a_tab_that_continues_a_session_on_the_target() {
        // Arrange
        let targets = || Ok(vec![york(vec![Agent::Claude])]);
        let options = parse_args(args(&["--resume", "4a230786-b4f3", "--from-top", "--ask-permissions", "--target", "york", "/home/me/no such dir here"])).unwrap();

        // Act: the started app re-reads the arguments the client built
        let request = resolve_request(&options, targets).unwrap().unwrap();
        let received = resolve_request(&parse_args(request_args(&request)).unwrap(), targets).unwrap().unwrap();

        // Assert: the directory is not looked up on this machine
        assert_eq!(received, request);
        assert_eq!(received.resume.as_deref(), Some("4a230786-b4f3"));
        assert_eq!(received.cwd.as_deref(), Some("/home/me/no such dir here"));
        assert!(received.ask_permissions);
        assert!(received.from_top);
        assert!(!received.submit);
    }

    #[test]
    fn resume_and_its_options_are_rejected_where_they_would_do_nothing() {
        let resolve = |values: &[&str]| {
            resolve_request(&parse_args(args(values)).unwrap(), || Ok(vec![york(vec![Agent::Claude, Agent::OpenCode])]))
        };

        assert!(resolve(&["--resume", "abc"]).is_ok());
        assert!(resolve(&["--resume", "--dangerously-skip-permissions"]).is_err());
        assert!(resolve(&["--resume", "../abc"]).is_err());
        assert!(resolve(&["--resume", "abc", "--mode", "terminal"]).is_err());
        assert!(resolve(&["--resume", "abc", "--agent", "opencode"]).is_err());
        assert!(resolve(&["-t", "--ask-permissions", "--mode", "terminal"]).is_err());
        assert!(resolve(&["-t", "--ask-permissions", "--agent", "opencode"]).is_err());
        assert!(resolve(&["-t", "--target", "york", "relative/dir"]).is_err());
        assert!(parse_args(args(&["--ask-permissions=no"])).is_err());
        assert!(resolve(&["--resume", "abc", "--from-top", "-p", "draft"]).is_ok());
        assert!(resolve(&["--resume", "abc", "--from-top", "-p", "sent", "--submit"]).is_err());
        assert!(resolve(&["--from-top"]).is_err());
        assert!(resolve(&["-t", "--from-top"]).is_err());
    }

    #[test]
    fn submit_survives_the_round_trip_to_the_app() {
        // Arrange
        let options = parse_args(args(&["-s", "-p", "run the daily task", "--agent", "codex"])).unwrap();

        // Act: the started app re-reads the arguments the client built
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
        // Arrange: a value can be passed in the next argument or after `=`. A value starting with -
        // is also read as a value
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
        // Arrange: like --target and the others, it needs something that opens a tab (-t / -p /
        // DIRECTORY)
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
        // Can be combined with a message on standard input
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
        // Arrange: the app's and the caller's cwd differ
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
        // Arrange: the path contains whitespace and quotes
        let executable = Path::new("/Applications/My \"Agent\" Chat's.app/Contents/MacOS/beckwell");

        // Act
        let script = install_script(executable);
        let escaped = applescript_escape(&script);

        // Assert: inside the AppleScript string, " and \ are not read as a terminator or escape
        assert_eq!(
            script,
            "mkdir -p '/usr/local/bin' && ln -sfn '/Applications/My \"Agent\" Chat'\\''s.app/Contents/MacOS/beckwell' '/usr/local/bin/beckwell'"
        );
        assert!(!escaped.replace("\\\\", "").replace("\\\"", "").contains(['"', '\\']));
    }
}
