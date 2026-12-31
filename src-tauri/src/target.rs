// Settings for targets (local / SSH / Kubernetes), and building the commands for each target
use portable_pty::CommandBuilder;
use serde::{Deserialize, Serialize};
use std::process::Command;

pub const LOCAL_TARGET: &str = "local";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TargetConfig {
    pub name: String,
    // The target passed to ssh (a Host in ~/.ssh/config, or user@host)
    pub ssh: Option<String>,
    pub kubernetes: Option<KubernetesConfig>,
    pub working_directory: Option<String>,
    // Agents available on this target (claude / codex). Both when omitted. Those not listed cannot
    // be chosen on the new-tab screen
    pub agents: Option<Vec<Agent>>,
    // Start the agent without permission prompts (--dangerously-skip-permissions for Claude; no
    // approvals and no sandbox for Codex)
    #[serde(default)]
    pub skip_permissions: bool,
    // ssh agent forwarding (ssh only). Disabled with -a when omitted.
    // It is an Option so that, when written on a Kubernetes target, it is rejected as a settings
    // error (even when false)
    pub forward_agent: Option<bool>,
    // Avatar shown on the tab and at the start of the conversation. An http(s) URL or the path of a
    // local image file (avatar.rs)
    pub avatar: Option<String>,
    // Reverse tunnel for op-bridge (ssh only). Lets op on the target ask the Mac's 1Password for
    // reads
    pub op_bridge: Option<OpBridgeConfig>,
    // Commands started in place of claude / codex / opencode on this target
    #[serde(default)]
    pub agent_commands: AgentCommands,
}

// The command started for each agent, such as a wrapper script. The arguments of the agent are
// added to it, so it must pass them on
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase", deny_unknown_fields)]
pub struct AgentCommands {
    claude: Option<String>,
    codex: Option<String>,
    opencode: Option<String>,
}

impl AgentCommands {
    fn get(&self, agent: Agent) -> Option<&str> {
        match agent {
            Agent::Claude => self.claude.as_deref(),
            Agent::Codex => self.codex.as_deref(),
            Agent::OpenCode => self.opencode.as_deref(),
            Agent::Shell => None,
        }
    }

    // In a terminal tab the command is typed into the shell, so anything the shell would interpret
    // is refused. `~` is refused too: a chat tab starts the command without expanding it
    pub fn validate(&self, label: &str) -> Result<(), String> {
        for (agent, command) in [("claude", &self.claude), ("codex", &self.codex), ("opencode", &self.opencode)] {
            let Some(command) = command else { continue };
            let allowed = |c: char| c.is_ascii_alphanumeric() || "_-./+@".contains(c) || (cfg!(windows) && ":\\".contains(c));
            // A relative path would start a file of the project that is open. A target's path is a Unix
            // one on Windows too
            let relative = command.contains(['/', '\\'])
                && !command.starts_with('/')
                && !(cfg!(windows) && std::path::Path::new(command).is_absolute());
            if command.is_empty() || command.starts_with('-') || relative || !command.chars().all(allowed) {
                return Err(format!(
                    "{label}.{agent}: write a command name in PATH or an absolute path, without arguments, spaces or symbols (use a wrapper script to add arguments): {command}"
                ));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OpBridgeConfig {
    // The home directory on the target. The forwarded socket is created in
    // <remoteHome>/.op-bridge/.
    // ssh's -R does not expand ~ on the target, so write an absolute path
    pub remote_home: String,
    // The socket name on the Mac (~/.op-bridge/<host>.sock). Also the name shown in the approval
    // dialog. Defaults to the target's name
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
    // Let `kubectl exec deploy/<name>` pick the pod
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
    // Agents available on this target (Shell is not included. Shell can always be opened)
    pub agents: Vec<Agent>,
    pub skip_permissions: bool,
    pub forward_agent: bool,
    pub avatar: Option<crate::avatar::Avatar>,
    pub op_bridge: Option<OpBridge>,
    pub agent_commands: AgentCommands,
    // Why agent_commands cannot be used (local only; a wrong target is refused by build_targets)
    pub agent_commands_error: Option<String>,
}

impl Target {
    pub fn local(working_directory: Option<String>) -> Self {
        Target {
            name: LOCAL_TARGET.to_string(),
            connection: Connection::Local,
            working_directory,
            agents: ALL_AGENTS.to_vec(),
            // Local cannot be written in config.yaml's targets, so there is no way to skip
            // permission prompts locally
            skip_permissions: false,
            forward_agent: false,
            avatar: None,
            op_bridge: None,
            agent_commands: AgentCommands::default(),
            agent_commands_error: None,
        }
    }

    // The program started for the agent. None for a plain shell
    pub fn agent_command(&self, agent: Agent) -> Option<&str> {
        self.agent_commands.get(agent).or(agent.command())
    }

    // The command line that starts the agent in a terminal tab (typed into the shell)
    fn terminal_command(&self, agent: Agent) -> Option<String> {
        let command = self.agent_command(agent)?;
        let args: &[&str] = match (agent, self.skip_permissions) {
            (Agent::Claude, true) => CLAUDE_SKIP_PERMISSIONS,
            (Agent::Codex, true) => CODEX_TERMINAL_SKIP_PERMISSIONS,
            _ => &[],
        };
        Some(std::iter::once(command).chain(args.iter().copied()).collect::<Vec<_>>().join(" "))
    }

    // Whether this agent may be started on this target. A plain shell can always be opened
    pub fn check_agent(&self, agent: Agent) -> Result<(), String> {
        if agent == Agent::Shell {
            return Ok(());
        }
        if let Some(error) = &self.agent_commands_error {
            return Err(error.clone());
        }
        if self.agents.contains(&agent) {
            Ok(())
        } else {
            // A main session of a project reads this too, and has no other way to learn what it can use there
            let available: Vec<String> = self.agents.iter().map(|agent| format!("{agent:?}")).collect();
            Err(format!("{agent:?} is not available on the target \"{}\". Available: {}", self.name, available.join(", ")))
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

// What a tab starts. shell is for terminal tabs only (a plain shell)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Agent {
    Claude,
    Codex,
    OpenCode,
    Shell,
}

// Names of removed agents (pi was removed in 0.58.0. CYBERNEURA-DEV-1573)
const REMOVED_AGENTS: &[&str] = &["pi"];

/// Removes the removed agents from the settings (YAML) before they are deserialized into Config.
/// If even one `targets[].agents: [claude, pi]` or `startupTab.agent: pi` written by an earlier
/// version remains, deserializing `Agent` fails and the whole file, including unrelated targets and
/// settings, can no longer be read.
/// A target whose `agents` becomes empty after the removal is rejected by `build_targets` as a
/// settings error (treating empty as "omitted" and allowing every agent would widen what is
/// available on a target the user had narrowed down)
pub fn drop_removed_agents(doc: &mut serde_yaml::Mapping) {
    let removed = |value: &serde_yaml::Value| value.as_str().is_some_and(|name| REMOVED_AGENTS.contains(&name));
    if let Some(serde_yaml::Value::Sequence(targets)) = doc.get_mut("targets") {
        for target in targets.iter_mut() {
            if let Some(serde_yaml::Value::Sequence(agents)) = target.get_mut("agents") {
                agents.retain(|agent| !removed(agent));
            }
        }
    }
    // Reset the startup tab to the default used when it is omitted (a local Claude chat)
    if doc.get("startupTab").and_then(|tab| tab.get("agent")).is_some_and(removed) {
        doc.remove("startupTab");
    }
}

// Agents available when a target omits agents
const ALL_AGENTS: [Agent; 3] = [Agent::Claude, Agent::Codex, Agent::OpenCode];

// Arguments added to skip permission prompts. The chat's `codex app-server` has no flag matching
// the terminal's `--dangerously-bypass-approvals-and-sandbox`, so pass them as config overrides
// (-c) (they become the default approval policy and sandbox of thread/start. Checked with codex
// 0.162)
const CLAUDE_SKIP_PERMISSIONS: &[&str] = &["--dangerously-skip-permissions"];
const CODEX_TERMINAL_SKIP_PERMISSIONS: &[&str] = &["--dangerously-bypass-approvals-and-sandbox"];
const CODEX_CHAT_SKIP_PERMISSIONS: &[&str] = &["-c", "approval_policy=\"never\"", "-c", "sandbox_mode=\"danger-full-access\""];

impl Agent {
    fn command(self) -> Option<&'static str> {
        match self {
            Agent::Claude => Some("claude"),
            Agent::Codex => Some("codex"),
            Agent::OpenCode => Some("opencode"),
            Agent::Shell => None,
        }
    }

    // For a tab that must ask even if the target's own settings skip permissions (defaultMode in
    // ~/.claude/settings.json, approval_policy in ~/.codex/config.toml). OpenCode has no such option
    pub fn chat_ask_permissions_args(self) -> &'static [&'static str] {
        match self {
            Agent::Claude => &["--permission-mode", "default"],
            Agent::Codex => &["-c", "approval_policy=\"on-request\"", "-c", "sandbox_mode=\"read-only\""],
            Agent::OpenCode | Agent::Shell => &[],
        }
    }

    // Arguments added to the start command when skipping permission prompts in a chat tab
    pub fn chat_skip_permissions_args(self) -> &'static [&'static str] {
        match self {
            Agent::Claude => CLAUDE_SKIP_PERMISSIONS,
            Agent::Codex => CODEX_CHAT_SKIP_PERMISSIONS,
            // OpenCode follows its own settings (permission)
            Agent::OpenCode | Agent::Shell => &[],
        }
    }
}

// A value starting with `-` in a command argument is interpreted as an ssh / kubectl option
// (e.g. ssh's `-oProxyCommand=...` can run any command)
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
                        "targets.{}.agents: list at least one of \"claude\", \"codex\" and \"opencode\"",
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

        config.agent_commands.validate(&format!("targets.{}.agentCommands", name))?;

        targets.push(Target {
            name: name.to_string(),
            connection,
            working_directory: config.working_directory.clone().filter(|d| !d.trim().is_empty()),
            agents,
            skip_permissions: config.skip_permissions,
            forward_agent: config.forward_agent.unwrap_or(false),
            avatar,
            op_bridge,
            agent_commands: config.agent_commands.clone(),
            agent_commands_error: None,
        });
    }
    Ok(targets)
}

// The socket path goes into `-R <remote>:<local>`. ssh splits on `:` and consumes `\\` as an
// escape. Whitespace is also rejected, as in home-files' `$(op-bridge ssh-forward-arg ...)`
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

// The `-o ControlPath=none -R <remote>:<local>` added to ssh. ControlPath=none keeps the forward
// off the master connection of connection sharing (ControlMaster) (otherwise the forward remains
// after the tab is closed). Adds nothing when the op-bridge daemon is not running on the Mac (no
// socket).
// The forwarded socket gets a different name for each ssh. sshd does not remove the socket file on
// disconnect, so with the same name the next connection fails to bind (op-bridge on the target
// removes sockets that do not connect and looks for a live one)
#[cfg(unix)]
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

// The op-bridge daemon listens on a Unix socket. Windows has none, so nothing is added
#[cfg(not(unix))]
fn op_bridge_forward(_op: &OpBridge, _local_dir: &std::path::Path) -> Option<[String; 4]> {
    None
}

pub fn expand_home(path: &str) -> String {
    if path == "~" || path.starts_with("~/") {
        if let Some(home) = dirs::home_dir() {
            return format!("{}{}", home.to_string_lossy(), &path[1..]);
        }
    }
    path.to_string()
}

// Makes a canonicalize result usable by other programs. On Windows, canonicalize returns
// `\\?\C:\...`; as a working directory, cmd.exe rejects it and Claude Code names its record
// directory differently
pub(crate) fn plain_path(path: std::path::PathBuf) -> std::path::PathBuf {
    #[cfg(windows)]
    if let Some(rest) = path.to_str().and_then(|p| p.strip_prefix(r"\\?\")) {
        if !rest.starts_with("UNC\\") {
            return std::path::PathBuf::from(rest);
        }
    }
    path
}

pub(crate) fn sh_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

// The argument for sh's `cd --`. `~` is not expanded inside quotes, so it is replaced with $HOME
fn cd_argument(directory: &str) -> String {
    if directory == "~" {
        "\"$HOME\"".to_string()
    } else if let Some(rest) = directory.strip_prefix("~/") {
        format!("\"$HOME\"/{}", sh_quote(rest))
    } else {
        sh_quote(directory)
    }
}

// The login shell used on the target. Containers may have no SHELL; then bash if available,
// otherwise sh.
// A macro because it is passed to concat!
macro_rules! login_shell {
    () => {
        "${SHELL:-$(command -v bash || echo /bin/sh)}"
    };
}

// sh script that starts argv (used both locally and on the target).
// Some environments set PATH only in rc files for interactive shells such as .zshrc, so go through
// an interactive login shell (-lic).
// So that what the rc files print (banners, "no job control" warnings) does not mix into the
// relayed JSON lines, stdout and stderr are discarded while the rc runs, and restored from fd 3 / 4
// when the command is exec'd.
// Every step is replaced with exec, so the PID of the process that started this script becomes the
// PID of the program started last (the app sends SIGTERM to that PID).
// However, bash 3.2 (macOS's /bin/bash) closes fd 3 and above when starting as an interactive
// login shell, so first try writing to fd 3, and if that fails use a non-interactive login shell
// (-lc)
fn launch_script(working_directory: Option<&str>, argv: &[String]) -> String {
    let mut script = String::new();
    if let Some(directory) = working_directory {
        script.push_str(&format!("cd -- {} || exit 1\n", cd_argument(directory)));
    }
    // Do not show stdin to the rc either (if the rc reads it, the first JSON line is lost). Even if
    // the rc runs cd, it returns to the original directory before exec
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

// The program and arguments started locally (ssh / kubectl). None for the local target.
// op_bridge_dir is the directory of op-bridge's sockets on the Mac. It is passed only for
// connections that last while the tab is open (the terminal and chat agents) and adds the op-bridge
// reverse tunnel (on short ssh runs such as fetching lists, each run would leave an unusable socket
// on the target)
fn connector(target: &Target, tty: bool, op_bridge_dir: Option<&std::path::Path>, remote_command: &[String]) -> Option<Vec<String>> {
    match &target.connection {
        Connection::Local => None,
        Connection::Ssh(destination) => {
            let mut args = vec!["ssh".to_string()];
            if tty {
                args.push("-t".into());
            } else {
                // When connected through a pipe, prompts such as passwords cannot be answered, so
                // fail instead of asking.
                // Send keepalives so a silently dropped connection is noticed within about a minute
                // (a chat tab has no other way to know than waiting for the disconnect)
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
            // Pass -a explicitly even when disabled, so ForwardAgent yes in ~/.ssh/config does not
            // apply
            args.push(if target.forward_agent { "-A" } else { "-a" }.into());
            if let (Some(op), Some(dir)) = (&target.op_bridge, op_bridge_dir) {
                if let Some(forward) = op_bridge_forward(op, dir) {
                    args.extend(forward);
                }
            }
            args.extend(["--".into(), destination.clone()]);
            // ssh joins the remaining arguments with spaces and passes them to the remote login
            // shell, so quote them into one string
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

#[cfg(not(windows))]
fn local_shell() -> String {
    std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".to_string())
}

// The command that starts argv with stdin / stdout connected through pipes (for chat tabs).
// GUI apps do not inherit the shell's PATH, so the things started locally (claude / codex / ssh /
// kubectl) also go through an interactive login shell via launch_script (during development the
// terminal's PATH is inherited, so they are found even with -lc).
// The script replaces itself with exec all the way, so the child process's PID points to the
// started program itself.
// On Windows they are started directly without a local shell (pipe_command_with below)
pub fn pipe_command(target: &Target, working_directory: Option<&str>, argv: &[String]) -> Command {
    pipe_command_with(target, working_directory, argv, None)
}

// For the chat tab's agent. It lasts while the tab is open, so the op-bridge reverse tunnel is
// added
pub fn agent_pipe_command(target: &Target, working_directory: Option<&str>, argv: &[String]) -> Command {
    pipe_command_with(target, working_directory, argv, op_bridge_socket_dir().as_deref())
}

#[cfg(not(windows))]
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

// Windows GUI apps inherit the user's PATH, so no login shell is put in between (sh may not exist
// either).
// The script run on the target is the same as on Unix
#[cfg(windows)]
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
    let (argv, directory) = match connector(target, false, op_bridge_dir, &remote_command) {
        Some(args) => (args, None),
        None => (argv.to_vec(), working_directory),
    };
    let mut command = Command::new(windows::resolve_program(&argv[0]));
    command.args(&argv[1..]);
    if let Some(directory) = directory {
        command.current_dir(expand_home(directory));
    }
    command.env(windows::NO_CURRENT_DIRECTORY_ENV, "1");
    hide_console(&mut command);
    command
}

// Starting a console program from a GUI app opens a console window each time. Does nothing outside
// Windows
pub(crate) fn hide_console(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    let _ = command;
}

#[cfg(windows)]
pub(crate) mod windows {
    use std::path::{Path, PathBuf};

    // cmd.exe looks for a bare command name in the working directory before PATH. The working
    // directory is the project the user opened, so a .cmd shim (the claude / codex npm installs)
    // would start a node.exe or similar placed there.
    // With this variable, cmd.exe does not search the working directory. Descendants inherit it
    pub const NO_CURRENT_DIRECTORY_ENV: &str = "NoDefaultCurrentDirectoryInExePath";

    // CreateProcess only looks up .exe on PATH. codex and others installed by npm are .cmd, so look
    // up with the extension added.
    // If nothing is found, return the name as is (the caller sees it as a start failure)
    pub fn resolve_program(name: &str) -> PathBuf {
        if name.contains(['/', '\\']) || Path::new(name).extension().is_some() {
            return PathBuf::from(name);
        }
        let path = std::env::var_os("PATH").unwrap_or_default();
        // The install location of Claude Code's native build (~/.local/bin) may not be on PATH
        let local_bin = dirs::home_dir().map(|home| home.join(".local").join("bin"));
        if let Some(found) = find_in(std::env::split_paths(&path).chain(local_bin), name) {
            return found;
        }
        if name == "sh" {
            if let Some(found) = git_sh() {
                return found;
            }
        }
        PathBuf::from(name)
    }

    fn find_in(directories: impl Iterator<Item = PathBuf>, name: &str) -> Option<PathBuf> {
        for directory in directories {
            // Relative entries (`.` or empty) point to the working directory, so nothing is started
            // from them
            if !directory.is_absolute() {
                continue;
            }
            for extension in ["exe", "cmd", "bat", "com"] {
                let candidate = directory.join(format!("{}.{}", name, extension));
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
        None
    }

    #[cfg(test)]
    pub fn find_in_for_test(directories: Vec<PathBuf>, name: &str) -> Option<PathBuf> {
        find_in(directories.into_iter(), name)
    }

    // Git for Windows' sh. An app started from Explorer has only Git\cmd on PATH, so sh is not
    // found.
    // Use bin\sh.exe rather than usr\bin\sh.exe (it adds usr\bin, which has grep and awk, to PATH
    // before starting)
    fn git_sh() -> Option<PathBuf> {
        let mut roots: Vec<PathBuf> = Vec::new();
        // The variable that tells Claude Code where bash is (<Git>\bin\bash.exe)
        if let Some(bash) = std::env::var_os("CLAUDE_CODE_GIT_BASH_PATH") {
            if let Some(root) = Path::new(&bash).parent().and_then(Path::parent) {
                roots.push(root.to_path_buf());
            }
        }
        let path = std::env::var_os("PATH").unwrap_or_default();
        if let Some(git) = find_in(std::env::split_paths(&path), "git") {
            // <Git>\cmd\git.exe
            if let Some(root) = git.parent().and_then(Path::parent) {
                roots.push(root.to_path_buf());
            }
        }
        for variable in ["ProgramFiles", "ProgramFiles(x86)"] {
            if let Some(base) = std::env::var_os(variable) {
                roots.push(Path::new(&base).join("Git"));
            }
        }
        if let Some(base) = std::env::var_os("LOCALAPPDATA") {
            roots.push(Path::new(&base).join("Programs").join("Git"));
        }
        roots.into_iter().map(|root| root.join("bin").join("sh.exe")).find(|sh| sh.is_file())
    }

    // The terminal tab's shell. PowerShell 7 if present, otherwise the Windows PowerShell bundled
    // with Windows
    pub fn local_shell() -> PathBuf {
        let path = std::env::var_os("PATH").unwrap_or_default();
        find_in(std::env::split_paths(&path), "pwsh").unwrap_or_else(|| PathBuf::from("powershell.exe"))
    }

    // Stops a process together with its descendants. Windows has nothing like SIGTERM, and a
    // program started through a .cmd (node, a child of cmd.exe) remains when only the started child
    // process is stopped
    pub fn kill_process_tree(pid: u32) {
        let mut command = std::process::Command::new("taskkill");
        command
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        super::hide_console(&mut command);
        let _ = command.status();
    }
}

// sh script that opens the terminal's shell on the target. It moves to the working directory, runs
// the agent through an interactive login shell if one was chosen, and moves on to a login shell
// when that ends.
// Typing the command after the shell opens is not used: when ssh asks for a password or host key
// confirmation, the input sent earlier would be read as the answer
fn remote_pty_script(working_directory: Option<&str>, agent_command: Option<&str>) -> String {
    let mut script = String::new();
    if let Some(directory) = working_directory {
        script.push_str(&format!("cd -- {} || exit 1\n", cd_argument(directory)));
    }
    script.push_str(concat!("s=\"", login_shell!(), "\"\n"));
    if let Some(command) = agent_command {
        script.push_str(&format!("\"$s\" -lic {}\n", sh_quote(command)));
    }
    script.push_str("exec \"$s\" -l");
    script
}

// The shell started in a PTY (for terminal tabs)
#[cfg(not(windows))]
pub fn pty_command(target: &Target, agent: Agent) -> CommandBuilder {
    let mut command = CommandBuilder::new(local_shell());
    let remote_command = vec![
        "sh".to_string(),
        "-c".to_string(),
        remote_pty_script(target.working_directory.as_deref(), target.terminal_command(agent).as_deref()),
    ];
    match connector(target, true, op_bridge_socket_dir().as_deref(), &remote_command) {
        Some(args) => {
            // Look up ssh / kubectl on the interactive login shell's PATH too. It is attached to a
            // terminal, so the rc output is shown as is
            command.args(["-lic", "exec \"$@\"", "sh"]);
            command.args(args);
        }
        None => {
            command.args(["-l", "-i"]);
        }
    }
    command
}

// On Windows, PowerShell is started locally, and ssh / kubectl remotely, directly in a PTY (ConPTY)
#[cfg(windows)]
pub fn pty_command(target: &Target, agent: Agent) -> CommandBuilder {
    let remote_command = vec![
        "sh".to_string(),
        "-c".to_string(),
        remote_pty_script(target.working_directory.as_deref(), target.terminal_command(agent).as_deref()),
    ];
    let mut command = match connector(target, true, None, &remote_command) {
        Some(args) => {
            let mut command = CommandBuilder::new(windows::resolve_program(&args[0]));
            command.args(&args[1..]);
            command
        }
        None => {
            let mut command = CommandBuilder::new(windows::local_shell());
            command.arg("-NoLogo");
            command
        }
    };
    command.env(windows::NO_CURRENT_DIRECTORY_ENV, "1");
    command
}

// The command line sent as the first input after the local shell opens.
// startupCommand is for the plain shell; when an agent is chosen, only its command is run.
// Remotely, pty_command passes it as the startup command, so nothing is sent.
// With restore_cwd, it returns to the given directory even if the rc files ran cd. The directory
// name is not typed; it is passed in an environment variable (CWD_ENV, set by spawn_shell). If it
// were sent as keystrokes, even quoted, control characters in the name (such as Ctrl-U, and when
// the locale is not UTF-8, bytes in the middle of multibyte characters) would be interpreted by the
// line editor as editing keys, and the rest would run as a command (the directory name may have
// been chosen by someone else)
pub const CWD_ENV: &str = "BECKWELL_CWD";

pub fn pty_initial_input(target: &Target, agent: Agent, startup_command: Option<&str>, restore_cwd: bool) -> Option<String> {
    if !target.is_local() {
        return None;
    }
    let input = match target.terminal_command(agent) {
        Some(command) => Some(command),
        None => startup_command.map(|c| c.to_string()),
    };
    // The Windows shell (PowerShell) cannot read sh syntax. cwd is passed at start, so no input to
    // return to it is sent
    if !restore_cwd || cfg!(windows) {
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

    #[test]
    fn drop_removed_agents_keeps_a_config_written_with_pi_readable() {
        // Arrange: settings written by a version from before pi was removed
        let mut doc: serde_yaml::Mapping = serde_yaml::from_str(
            "targets:\n  - name: amedeo\n    ssh: amedeo\n    agents: [claude, pi]\n  - name: only-pi\n    ssh: only-pi\n    agents: [pi]\n  - name: york\n    ssh: york\nstartupTab:\n  mode: chat\n  agent: pi\n",
        )
        .unwrap();

        // Act
        drop_removed_agents(&mut doc);
        let targets: Vec<TargetConfig> = serde_yaml::from_value(doc.get("targets").unwrap().clone()).unwrap();

        // Assert: only pi is dropped, and the other targets are read as is. A target that had only
        // pi becomes empty, and build_targets rejects it
        assert_eq!(targets[0].agents, Some(vec![Agent::Claude]));
        assert_eq!(targets[1].agents, Some(vec![]));
        assert_eq!(targets[2].agents, None);
        assert!(build_targets(&targets).is_err());
        assert!(build_targets(&[targets[0].clone(), targets[2].clone()]).is_ok());
        assert!(doc.get("startupTab").is_none());
    }

    #[test]
    fn drop_removed_agents_leaves_other_startup_tabs_alone() {
        // Arrange
        let mut doc: serde_yaml::Mapping = serde_yaml::from_str("startupTab:\n  mode: terminal\n  agent: shell\n").unwrap();

        // Act
        drop_removed_agents(&mut doc);

        // Assert
        assert!(doc.get("startupTab").is_some());
    }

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
            agent_commands: AgentCommands::default(),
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
            agent_commands: AgentCommands::default(),
            agent_commands_error: None,
        }
    }

    fn strings(values: &[&str]) -> Vec<String> {
        values.iter().map(|v| v.to_string()).collect()
    }

    // Check against what sh actually interprets (rather than copying the quoting rules by hand and
    // comparing)
    #[cfg(unix)]
    fn sh_eval(script: &str) -> String {
        let output = Command::new("sh").arg("-c").arg(script).output().unwrap();
        String::from_utf8(output.stdout).unwrap()
    }

    #[cfg(unix)]
    #[test]
    fn sh_quote_round_trips_through_sh() {
        // Arrange
        let value = "it's a \"test\" $HOME `id` \\ ; | &\nnext";

        // Act
        let printed = sh_eval(&format!("printf %s {}", sh_quote(value)));

        // Assert
        assert_eq!(printed, value);
    }

    #[cfg(unix)]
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

    #[cfg(unix)]
    #[test]
    fn launch_script_runs_argv_and_hides_rc_output() {
        // Arrange: instead of rc files, use a fake shell that writes to stdout and stderr and then
        // exec's argv
        let dir = std::env::temp_dir().join(format!("beckwell-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // macOS's temporary directory is behind a symbolic link, so make it comparable with pwd -P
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

        // Assert: argv arrives as is, runs in the working directory, and the rc output appears on
        // neither stream
        let stdout = String::from_utf8(output.stdout).unwrap();
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert_eq!(stdout, format!("{}\na b|c'd|", dir.to_string_lossy()));
        assert_eq!(stderr, "err\n");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    // Check the real per-shell differences a fake shell cannot show (bash 3.2 closes fd 3 and above
    // as an interactive login shell)
    #[cfg(unix)]
    #[test]
    fn launch_script_works_with_real_login_shells() {
        // Arrange: use a HOME without rc files so the user's rc does not affect the result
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

            // Assert: the output arrives as is, and when the command is missing the reason goes to
            // stderr
            assert_eq!(String::from_utf8_lossy(&ok.stdout), "out", "stdout with {}", shell);
            assert_eq!(String::from_utf8_lossy(&ok.stderr), "err", "stderr with {}", shell);
            assert!(!missing.status.success(), "exit status with {}", shell);
            assert!(!missing.stderr.is_empty(), "error message with {}", shell);
        }

        // Act: it can start even without SHELL (containers)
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

    #[cfg(unix)]
    #[test]
    fn launch_script_fails_when_working_directory_is_missing() {
        // Arrange
        let script = launch_script(Some("/nonexistent/beckwell"), &strings(&["echo", "started"]));

        // Act
        let output = Command::new("sh").arg("-c").arg(&script).output().unwrap();

        // Assert: it does not start in another directory
        assert!(!output.status.success());
        assert_eq!(String::from_utf8(output.stdout).unwrap(), "");
    }

    // Like an app started from the GUI, start with nothing on PATH and find the command on the PATH
    // set by the login shell's rc
    #[cfg(unix)]
    #[test]
    fn pipe_command_finds_local_command_through_interactive_login_shell() {
        // Arrange: create a HOME that sets PATH only in the interactive shell's rc (.zshrc)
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

        // Assert: the rc output does not mix in, and only the command's output arrives
        assert_eq!(String::from_utf8_lossy(&output.stdout), "tool:a b");
        assert!(output.status.success());
        std::fs::remove_dir_all(&home).unwrap();
    }

    // A HOME that sets PATH only in .zshrc and also runs cd and reads stdin. A command placed in
    // bin is found on PATH
    #[cfg(unix)]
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

    #[cfg(unix)]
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

    // The app sends SIGTERM to the PID of the child it started, so the program that runs last must
    // have that PID.
    // Even if the rc runs cd or reads stdin, the working directory and the first input line are
    // kept
    #[cfg(unix)]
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

    // On the remote path, the script run on the target is nested inside the local script.
    // With a fake ssh (joins its arguments and has sh interpret them, standing in for the target's
    // login shell), check that quoting survives both levels and comes back unchanged
    #[cfg(unix)]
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
            agent_commands: AgentCommands::default(),
            agent_commands_error: None,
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

    #[cfg(unix)]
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
            agent_commands: AgentCommands::default(),
            agent_commands_error: None,
        };
        let remote_command = strings(&["sh", "-c", "echo 'a b'"]);

        // Act
        let args = connector(&target, false, None, &remote_command).unwrap();

        // Assert: when the remote shell interprets it, it comes back as the original 3 arguments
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
            agent_commands: AgentCommands::default(),
            ..ssh_config("k", "unused")
        };
        assert!(build_targets(&[kubernetes]).unwrap_err().contains("opBridge"));
    }

    #[cfg(unix)]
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

    #[cfg(unix)]
    #[test]
    fn op_bridge_forward_goes_only_on_connections_given_the_socket_dir() {
        // Arrange
        let dir = std::env::temp_dir().join(format!("beckwell-op-bridge-connector-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let _listener = std::os::unix::net::UnixListener::bind(dir.join("amedeo.sock")).unwrap();
        let config = TargetConfig {
            op_bridge: Some(OpBridgeConfig { remote_home: "/home/ytyng".into(), host: None }),
            agent_commands: AgentCommands::default(),
            ..ssh_config("amedeo", "user@host")
        };
        let target = build_targets(&[config]).unwrap().remove(0);
        let without = build_targets(&[ssh_config("plain", "user@host")]).unwrap().remove(0);
        let remote_command = strings(&["true"]);

        // Act
        let long_lived = connector(&target, false, Some(&dir), &remote_command).unwrap();
        let short_lived = connector(&target, false, None, &remote_command).unwrap();
        let not_configured = connector(&without, true, Some(&dir), &remote_command).unwrap();

        // Assert: -R comes before the destination (--)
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

        // Assert: by default -a is passed explicitly to disable it. It cannot be written for
        // Kubernetes, even as false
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
        let path = if cfg!(windows) { r"C:\icons\york.jpg" } else { "/icons/york.jpg" };
        let file = TargetConfig { avatar: Some(path.into()), ..ssh_config("b", "host") };
        let targets = build_targets(&[url, file, ssh_config("c", "host")]).unwrap();
        assert_eq!(targets[0].avatar, Some(crate::avatar::Avatar::Url("https://example.com/york.png".into())));
        assert_eq!(targets[1].avatar, Some(crate::avatar::Avatar::File(path.into())));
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

        // Assert: both when omitted. When given, only agents not listed are rejected. A plain shell
        // can always be opened
        assert!(default.check_agent(Agent::Claude).is_ok());
        assert!(default.check_agent(Agent::Codex).is_ok());
        assert!(claude_only.check_agent(Agent::Claude).is_ok());
        assert_eq!(claude_only.check_agent(Agent::Codex).unwrap_err(), "Codex is not available on the target \"a\". Available: Claude");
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

    #[cfg(unix)]
    #[test]
    fn skip_permissions_adds_each_agents_flag_to_local_terminal_input() {
        // Arrange
        let mut local = Target::local(None);
        local.skip_permissions = true;

        // Act / Assert: nothing is added to the plain shell's startupCommand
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

    fn agent_commands(yaml: &str) -> AgentCommands {
        serde_yaml::from_str(yaml).unwrap()
    }

    #[test]
    fn agent_commands_replace_only_the_command_of_that_agent() {
        // Arrange
        let mut local = Target::local(None);
        local.agent_commands = agent_commands("{opencode: opencode-min, claude: /opt/my-claude}");
        local.skip_permissions = true;
        let mut config = ssh_config("a", "user@host");
        config.agent_commands = agent_commands("codex: codex-wrapper");
        let remote = build_targets(&[config]).unwrap().remove(0);

        // Act / Assert
        assert_eq!(pty_initial_input(&local, Agent::OpenCode, None, false), Some("opencode-min".to_string()));
        assert_eq!(
            pty_initial_input(&local, Agent::Claude, None, false),
            Some("/opt/my-claude --dangerously-skip-permissions".to_string())
        );
        assert_eq!(local.agent_command(Agent::Codex), Some("codex"));
        assert_eq!(local.agent_command(Agent::Shell), None);
        assert_eq!(remote.agent_command(Agent::Codex), Some("codex-wrapper"));
        assert_eq!(remote.agent_command(Agent::OpenCode), Some("opencode"));
    }

    #[cfg(unix)]
    #[test]
    fn remote_terminals_start_the_command_of_the_target() {
        // Arrange
        let mut config = ssh_config("a", "user@host");
        config.agent_commands = agent_commands("codex: codex-wrapper");
        let ssh = build_targets(&[config]).unwrap().remove(0);
        let kubernetes = Target { agent_commands: agent_commands("codex: codex-wrapper"), ..kubernetes_target() };

        for target in [ssh, kubernetes] {
            // Act
            let argv = pty_command(&target, Agent::Codex).get_argv().iter().map(|a| a.to_string_lossy().into_owned()).collect::<Vec<_>>().join(" ");

            // Assert
            assert!(argv.contains("codex-wrapper"), "{argv}");
        }
    }

    #[test]
    fn agent_commands_refuse_what_a_shell_would_interpret() {
        for command in ["", "-x", "opencode --auto", "a;b", "$(a)", "~/bin/a", "./a", "bin/a", "a\nb", "a'b", "a|b"] {
            let commands = AgentCommands { opencode: Some(command.to_string()), ..Default::default() };
            assert!(commands.validate("agentCommands").is_err(), "{command:?}");

            let mut config = ssh_config("a", "user@host");
            config.agent_commands = commands;
            assert!(build_targets(&[config]).is_err(), "{command:?}");
        }
        assert!(agent_commands("{opencode: opencode-min, codex: /usr/local/bin/codex_2.0}").validate("agentCommands").is_ok());
        assert!(serde_yaml::from_str::<AgentCommands>("shell: fish").is_err());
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

    // Windows passes the command line as one string (up to 32,767 characters). The longest
    // persistent session script must fit when used as an ssh argument (if it does not, starting
    // fails on Windows)
    #[test]
    fn persistent_session_command_fits_the_windows_command_line() {
        // Arrange
        let target = build_targets(&[ssh_config("a", "user@host")]).unwrap().remove(0);
        let request = crate::persistent_session::PersistentRequest { id: "0".repeat(36), attach: false };
        let agent = strings(&["claude", "-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--include-partial-messages", "--permission-prompt-tool", "stdio", "--dangerously-skip-permissions", "--model", "some-long-model-name", "--resume", &"0".repeat(36), "--replay-user-messages"]);
        let argv = crate::persistent_session::session_argv(&request, agent).unwrap();
        let remote = strings(&["sh", "-c", &launch_script(Some("~/some/long/working/directory"), &argv)]);

        // Act
        let args = connector(&target, false, None, &remote).unwrap();

        // Assert: it fits even after adding per-argument quotes and separators and escapes for "
        // and \ (counting generously as double)
        let length: usize = args.iter().map(|a| a.len() + 3 + a.matches(['"', '\\']).count()).sum();
        assert!(length < 32_767, "{} characters", length);
    }

    #[cfg(windows)]
    #[test]
    fn pty_initial_input_sends_no_sh_syntax_on_windows() {
        // Arrange
        let local = Target::local(None);

        // Act / Assert: cwd is passed at start, so `cd -- "$VAR" &&`, which PowerShell cannot read,
        // is not sent
        assert_eq!(pty_initial_input(&local, Agent::Codex, None, true), Some("codex".to_string()));
        assert_eq!(pty_initial_input(&local, Agent::Shell, None, true), None);
    }

    #[cfg(windows)]
    #[test]
    fn resolve_program_finds_cmd_shims_and_leaves_unknown_names() {
        // Arrange: put a directory containing only a .cmd, like the commands npm installs, at the
        // front of PATH
        let dir = std::env::temp_dir().join(format!("beckwell-resolve-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let shim = dir.join("beckwell-test-shim.cmd");
        std::fs::write(&shim, "@echo off\r\necho shim:%1\r\n").unwrap();
        let path = std::env::join_paths(
            std::iter::once(dir.clone()).chain(std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())),
        )
        .unwrap();
        // PATH is process-wide, but this only adds to it, so it does not affect tests running in
        // parallel
        std::env::set_var("PATH", &path);

        // Act
        let found = windows::resolve_program("beckwell-test-shim");
        let missing = windows::resolve_program("beckwell-no-such-command");
        let explicit = windows::resolve_program(r"C:\somewhere\tool");
        let output = pipe_command(&Target::local(None), Some(dir.to_str().unwrap()), &strings(&["beckwell-test-shim", "a"]))
            .output()
            .unwrap();

        // Assert: the .cmd becomes a path with the extension and can be started as is
        assert_eq!(found, shim);
        assert_eq!(missing, std::path::PathBuf::from("beckwell-no-such-command"));
        assert_eq!(explicit, std::path::PathBuf::from(r"C:\somewhere\tool"));
        assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "shim:a");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn cmd_shim_does_not_run_a_program_planted_in_the_working_directory() {
        // Arrange: in a PATH directory, put a shim that calls another command by bare name, and the
        // real one; in the working directory (the opened project), put a fake with the same name
        let root = std::env::temp_dir().join(format!("beckwell-plant-{}", std::process::id()));
        let bin = root.join("bin");
        let project = root.join("project");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::create_dir_all(&project).unwrap();
        let shim = bin.join("beckwell-plant-shim.cmd");
        std::fs::write(&shim, "@echo off\r\nbeckwell-plant-tool\r\n").unwrap();
        std::fs::write(bin.join("beckwell-plant-tool.cmd"), "@echo real\r\n").unwrap();
        std::fs::write(project.join("beckwell-plant-tool.cmd"), "@echo planted\r\n").unwrap();
        let path = std::env::join_paths(
            std::iter::once(bin.clone()).chain(std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())),
        )
        .unwrap();
        let run = |command: &mut Command| {
            let output = command.env("PATH", &path).output().unwrap();
            String::from_utf8_lossy(&output.stdout).trim().to_string()
        };

        // Act
        let guarded = run(&mut pipe_command(&Target::local(None), project.to_str(), &strings(&[shim.to_str().unwrap()])));
        let mut bare = Command::new(&shim);
        bare.current_dir(&project).env_remove(windows::NO_CURRENT_DIRECTORY_ENV);
        let unguarded = run(&mut bare);
        let relative = std::env::split_paths(".;bin").collect::<Vec<_>>();

        // Assert: without the guard the fake runs (this test can reproduce the danger), but with
        // pipe_command the real one runs
        assert_eq!(unguarded, "planted");
        assert_eq!(guarded, "real");
        assert!(windows::find_in_for_test(relative, "beckwell-plant-tool").is_none());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn plain_path_drops_the_verbatim_prefix_of_canonicalize() {
        // Arrange
        let dir = std::env::temp_dir();

        // Act
        let plain = plain_path(dir.canonicalize().unwrap());

        // Assert
        assert!(!plain.to_string_lossy().starts_with(r"\\?\"), "{}", plain.display());
        assert!(plain.is_dir());
        assert_eq!(
            plain_path(std::path::PathBuf::from(r"\\?\UNC\server\share")),
            std::path::PathBuf::from(r"\\?\UNC\server\share")
        );
    }

    #[cfg(unix)]
    #[test]
    fn pty_initial_input_restores_explicit_directory_before_agent() {
        // Arrange: reproduce the shell after the rc files moved it. The directory name includes a
        // control character (Ctrl-U) that the line editor would interpret as an editing key if
        // typed
        let local = Target::local(None);
        let directory = std::env::temp_dir().canonicalize().unwrap().join(format!("beckwell-cd-\u{15}touch pwned #-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();

        // Act: run pwd in place of the agent
        let input = pty_initial_input(&local, Agent::Shell, Some("pwd"), true).unwrap();
        let output = Command::new("/bin/sh").args(["-c", &input]).env(CWD_ENV, &directory).current_dir("/").output().unwrap();
        let _ = std::fs::remove_dir(&directory);

        // Assert: the directory name is not in the typed characters
        assert!(output.status.success());
        assert_eq!(String::from_utf8_lossy(&output.stdout).trim_end_matches('\n'), directory.to_str().unwrap());
        assert!(!input.contains("pwned"));
        assert_eq!(pty_initial_input(&local, Agent::Codex, None, true), Some("cd -- \"$BECKWELL_CWD\" && codex".to_string()));
    }

    #[cfg(unix)]
    #[test]
    fn remote_pty_script_runs_agent_then_login_shell_in_working_directory() {
        // Arrange: a fake shell that only records the directory and arguments it was called with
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
            let target = Target { skip_permissions, ..Target::local(None) };
            let status = Command::new("sh")
                .arg("-c")
                .arg(remote_pty_script(working_directory, target.terminal_command(agent).as_deref()))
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
        // skipPermissions adds each agent's flag. Nothing is added to the plain shell
        assert_eq!(claude_skipping, (true, format!("{0}|-lic claude --dangerously-skip-permissions\n{0}|-l\n", here)));
        assert_eq!(codex_skipping, (true, "/|-lic codex --dangerously-bypass-approvals-and-sandbox\n/|-l\n".to_string()));
        assert_eq!(shell_skipping, (true, format!("{}|-l\n", here)));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
