// The backend of chat tabs. Starts an agent (Claude Code's stream-json, Codex's app-server) as a
// child process and relays JSON lines on stdin / stdout to and from the frontend. The JSON content
// is not interpreted
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ExitStatus, Stdio};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use crate::target::{Agent, Target};
use tauri::{AppHandle, Emitter, Manager};

// The grace period between asking to exit and switching to a forced kill
const EXIT_TIMEOUT: Duration = Duration::from_secs(2);

struct AgentProcess {
    child: Child,
    stdin: Arc<Mutex<ChildStdin>>,
}

#[derive(Default)]
struct Processes {
    map: HashMap<u32, AgentProcess>,
    // The largest ID accepted so far. So that IDs are not reused even if the page is reloaded, the
    // frontend numbers from the next one (reusing one would mix leftover events from the previous
    // process into the new session)
    highest_id: u32,
    // Advanced on every full stop (stop_all). The frontend attaches the generation it received from
    // agent_reset to agent_start, so that pending agent_start calls sent by the page before a
    // reload are rejected
    generation: u64,
    // Threads waiting for exits. Joined when the app quits, so the fallback to SIGKILL is completed
    reaping: Vec<JoinHandle<()>>,
}

#[derive(Default)]
pub struct AgentState {
    processes: Mutex<Processes>,
}

#[derive(Clone, Serialize)]
struct AgentLine {
    id: u32,
    line: String,
}

#[derive(Clone, Serialize)]
struct AgentExit {
    id: u32,
    code: Option<i32>,
}

#[derive(Clone, Serialize)]
pub struct AgentStarted {
    // The directory it was started in. None when remote and not specified (the directory on
    // connecting to the other side, which can't be known from here)
    cwd: Option<String>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentReset {
    highest_id: u32,
    generation: u64,
}

fn send_sigterm(child: &Child) {
    #[cfg(unix)]
    unsafe {
        libc::kill(child.id() as libc::pid_t, libc::SIGTERM);
    }
    // Windows has no way to ask a process to exit, so stop it right away along with its descendants
    // (the commands of running tools stop too)
    #[cfg(windows)]
    crate::target::windows::kill_process_tree(child.id());
    #[cfg(not(any(unix, windows)))]
    let _ = child;
}

fn wait_exit(child: &mut Child, timeout: Duration) -> Option<ExitStatus> {
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Some(status),
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(50));
            }
            _ => return None,
        }
    }
}

// Reaps a child process after SIGTERM has been sent. If it doesn't finish within the grace period,
// SIGKILL it. With SIGKILL, claude can't stop the commands of running tools, and those commands are
// left as orphans. With SIGTERM, claude stops them itself and then exits, so give it that chance
// first. Quitting the app waits for this function, so every wait has an upper bound
fn reap(mut child: Child) {
    if wait_exit(&mut child, EXIT_TIMEOUT).is_some() {
        return;
    }
    let _ = child.kill();
    if wait_exit(&mut child, EXIT_TIMEOUT).is_some() {
        return;
    }
    // Nothing more can be done for a process that doesn't end even after SIGKILL. Don't keep the
    // caller waiting; just keep reaping
    std::thread::spawn(move || {
        let _ = child.wait();
    });
}

// Ends a process removed from the list. SIGTERM is sent right here, and waiting for the exit
// happens on a separate thread so the caller doesn't wait
fn terminate(processes: &mut Processes, process: AgentProcess) {
    send_sigterm(&process.child);
    processes.reaping.retain(|handle| !handle.is_finished());
    processes.reaping.push(std::thread::spawn(move || reap(process.child)));
}

// Ends all remaining processes and advances the generation
fn stop_all(processes: &mut Processes) {
    processes.generation += 1;
    let drained: Vec<AgentProcess> = processes.map.drain().map(|(_, p)| p).collect();
    for process in drained {
        terminate(processes, process);
    }
}

// Called when the app quits. If the app exits while threads waiting for exits remain, the fallback
// to SIGKILL doesn't take effect, so wait for them to finish
pub fn stop_all_and_wait(app_handle: &AppHandle) {
    let state = app_handle.state::<AgentState>();
    let handles = {
        let mut processes = state.processes.lock().unwrap();
        stop_all(&mut processes);
        std::mem::take(&mut processes.reaping)
    };
    for handle in handles {
        let _ = handle.join();
    }
}

// The agents still running (a process leaves the list when it exits)
pub fn running_count(app_handle: &AppHandle) -> usize {
    app_handle.state::<AgentState>().processes.lock().unwrap().map.len()
}

// Called when the frontend initializes. On a page reload, ends any processes the previous page
// started that are still around. The frontend numbers from the one after highest_id and attaches
// the generation to subsequent agent_start calls
#[tauri::command]
pub async fn agent_reset(app_handle: AppHandle) -> AgentReset {
    let state = app_handle.state::<AgentState>();
    let mut processes = state.processes.lock().unwrap();
    stop_all(&mut processes);
    AgentReset {
        highest_id: processes.highest_id,
        generation: processes.generation,
    }
}

// Reads stdout / stderr line by line. Replaces invalid UTF-8 per line so that one bad line doesn't
// stop the relay
fn for_each_line(reader: impl std::io::Read, mut on_line: impl FnMut(String)) {
    let mut reader = BufReader::new(reader);
    let mut buf = Vec::new();
    loop {
        buf.clear();
        match reader.read_until(b'\n', &mut buf) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        let line = String::from_utf8_lossy(&buf);
        let line = line.trim_end_matches(['\n', '\r']);
        if !line.trim().is_empty() {
            on_line(line.to_string());
        }
    }
}

// The directory to start in. If cwd is empty, the target's workingDirectory. If that is missing
// too, home for local and None for remote (the directory on connecting to the other side)
pub fn resolve_cwd(target: &Target, cwd: Option<String>) -> Result<Option<String>, String> {
    let cwd = cwd
        .filter(|s| !s.trim().is_empty())
        .or_else(|| target.working_directory.clone());
    if !target.is_local() {
        // A remote directory can't be checked from here. If it is missing, the cd in the startup
        // script fails
        return Ok(cwd);
    }
    let cwd = cwd
        .or_else(|| dirs::home_dir().map(|p| p.to_string_lossy().into_owned()))
        .ok_or("Could not determine the working directory")?;
    let cwd = crate::target::expand_home(&cwd);
    if !std::path::Path::new(&cwd).is_dir() {
        return Err(format!("Working directory does not exist: {}", cwd));
    }
    Ok(Some(cwd))
}

#[derive(Clone, Copy)]
enum Permissions {
    AgentDefault,
    Skip,
    Ask,
}

impl Permissions {
    // The tab's request to ask wins over the target's skipPermissions
    fn of(target: &Target, ask: bool) -> Self {
        match (ask, target.skip_permissions) {
            (true, _) => Self::Ask,
            (false, true) => Self::Skip,
            (false, false) => Self::AgentDefault,
        }
    }
}

// What a project tab adds to the start of the agent (src/lib/projects/)
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectRequest {
    // How to work with projects, added to the agent's own system prompt
    instructions: String,
    // The name of the app's tool server. The frontend answers its calls (hostTools)
    tool_server: String,
}

// Starts an agent. target is the target's name (local when omitted). resume is the ID of a session
// to continue (only Claude uses it; for Codex the frontend sends thread/resume). ask_permissions
// turns off the target's skipPermissions for this tab. If persistent is
// set, starts an agent that runs detached on the target, or attaches to one that is running
// (persistent_session.rs). read_only is set for a sub-agent that must not change files. project is set for a project tab
#[tauri::command]
pub async fn agent_start(
    id: u32,
    generation: u64,
    target: Option<String>,
    agent: Option<Agent>,
    cwd: Option<String>,
    model: Option<String>,
    resume: Option<String>,
    ask_permissions: Option<bool>,
    read_only: Option<bool>,
    persistent: Option<crate::persistent_session::PersistentRequest>,
    project: Option<ProjectRequest>,
    app_handle: AppHandle,
) -> Result<AgentStarted, String> {
    let agent = agent.unwrap_or(Agent::Claude);
    let (target, _config) = super::resolve_target(target.as_deref())?;
    target.check_agent(agent)?;
    let mut cwd = resolve_cwd(&target, cwd)?;

    let read_only = read_only.unwrap_or(false);
    let permissions = match Permissions::of(&target, ask_permissions.unwrap_or(false)) {
        // Skipping every prompt would leave nothing of read-only
        Permissions::Skip if read_only => Permissions::AgentDefault,
        permissions => permissions,
    };
    let mut argv = target_argv(&target, agent, permissions, model, resume)?;
    if read_only {
        argv = read_only_argv(agent, target.is_local(), argv)?;
    }
    if let Some(project) = &project {
        crate::projects::check_target(&target)?;
        if agent == Agent::OpenCode {
            return Err("Project tabs are only available for Claude and Codex".into());
        }
        if persistent.is_some() {
            return Err("A project tab cannot be persistent: while disconnected, nobody would answer its tool calls".into());
        }
        // Codex receives both through thread/start, sent by the frontend
        if agent == Agent::Claude {
            argv.extend(claude_project_args(project)?);
        }
    }
    if let Some(persistent) = &persistent {
        if agent != Agent::Claude {
            return Err("Persistent sessions are only available for Claude".into());
        }
        crate::persistent_session::check_target(&target)?;
        // So that, on reconnecting, the user's messages sent while disconnected can also be rebuilt
        // from the output
        argv.push("--replay-user-messages".into());
        argv = crate::persistent_session::session_argv(persistent, argv)?;
        // When only attaching, don't move to the directory it was started in (so it can attach even
        // if that was deleted)
        if persistent.attach {
            cwd = None;
        }
    }

    let state = app_handle.state::<AgentState>();
    // Keep holding the lock from the generation check through registration. If stop_all (page
    // initialization, app quit) runs between starting and registering, it can't stop that process,
    // which is not in the list
    let (stdout, stderr) = {
        let mut processes = state.processes.lock().unwrap();
        if generation != processes.generation {
            return Err("The chat tabs were reset".into());
        }
        if processes.map.contains_key(&id) {
            return Err(format!("Agent process {} already exists", id));
        }
        processes.highest_id = processes.highest_id.max(id);

        // On a remote target, the child process is ssh / kubectl. Stopping it makes the agent on
        // the other side receive EOF on stdin, stop its running tools, and exit by itself (for a
        // persistent session only the relay ends)
        let mut command = crate::target::agent_pipe_command(&target, cwd.as_deref(), &argv);
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| match e.kind() {
                // On Windows it is started without sh in between, so a missing command is detected
                // here
                std::io::ErrorKind::NotFound => format!(
                    "Failed to start the agent: {} was not found. Install it and make sure it is in PATH",
                    command.get_program().to_string_lossy()
                ),
                _ => format!("Failed to start the agent: {}", e),
            })?;

        let (Some(stdin), Some(stdout), Some(stderr)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            send_sigterm(&child);
            reap(child);
            return Err("Failed to open the pipes of the agent".into());
        };
        processes.map.insert(
            id,
            AgentProcess {
                child,
                stdin: Arc::new(Mutex::new(stdin)),
            },
        );
        (stdout, stderr)
    };

    let app_for_stderr = app_handle.clone();
    std::thread::spawn(move || {
        for_each_line(stderr, |line| {
            let _ = app_for_stderr.emit("agent_stderr", AgentLine { id, line });
        });
    });

    let app_for_stdout = app_handle.clone();
    std::thread::spawn(move || {
        for_each_line(stdout, |line| {
            let _ = app_for_stdout.emit("agent_event", AgentLine { id, line });
        });

        // The process may be alive even after stdout closes (or on a read error). Until the exit is
        // confirmed, keep it in the list so agent_stop / stop_all can stop it, and end it from here
        // once the grace period passes
        let state = app_for_stdout.state::<AgentState>();
        let deadline = Instant::now() + EXIT_TIMEOUT;
        let code = loop {
            let mut processes = state.processes.lock().unwrap();
            // If it is not in the list, agent_stop / stop_all already removed it and they handle
            // the shutdown (agent_exit is not sent either)
            let Some(process) = processes.map.get_mut(&id) else {
                return;
            };
            match process.child.try_wait() {
                Ok(Some(status)) => {
                    processes.map.remove(&id);
                    break status.code();
                }
                Ok(None) if Instant::now() < deadline => {}
                _ => {
                    if let Some(process) = processes.map.remove(&id) {
                        terminate(&mut processes, process);
                    }
                    break None;
                }
            }
            drop(processes);
            std::thread::sleep(Duration::from_millis(50));
        };
        let _ = app_for_stdout.emit("agent_exit", AgentExit { id, code });
    });

    Ok(AgentStarted { cwd })
}

// agent_argv with the command the target uses for the agent (agentCommands)
fn target_argv(
    target: &Target,
    agent: Agent,
    permissions: Permissions,
    model: Option<String>,
    resume: Option<String>,
) -> Result<Vec<String>, String> {
    let mut argv = agent_argv(agent, target.is_local(), permissions, model, resume)?;
    if let Some(command) = target.agent_command(agent) {
        argv[0] = command.to_string();
    }
    Ok(argv)
}

// The command that starts the agent in the mode that exchanges JSON. local is whether the target is
// local (Claude in Chrome connects to the local Chrome extension, so it is enabled only for local)
fn agent_argv(
    agent: Agent,
    local: bool,
    permissions: Permissions,
    model: Option<String>,
    resume: Option<String>,
) -> Result<Vec<String>, String> {
    let model = model.filter(|m| !m.trim().is_empty());
    let argv: Vec<&str> = match agent {
        Agent::Claude => vec![
            "claude",
            "-p",
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
            "--verbose",
            "--include-partial-messages",
            "--permission-prompt-tool",
            "stdio",
        ],
        // Model and approval policy are not passed; it follows the defaults in the other side's
        // ~/.codex/config.toml (overridden with -c only for skipPermissions)
        Agent::Codex => vec!["codex", "app-server"],
        // The model and the session to continue are chosen by the frontend with ACP requests after
        // it starts
        Agent::OpenCode => vec!["opencode", "acp"],
        Agent::Shell => return Err("A shell cannot be opened in a chat tab".to_string()),
    };
    let mut argv: Vec<String> = argv.into_iter().map(String::from).collect();
    // In -p (print) mode Claude in Chrome is disabled by default, and the claude-in-chrome MCP is
    // loaded only when --chrome is passed (checked with 2.1.305)
    if agent == Agent::Claude && local {
        argv.push("--chrome".into());
    }
    let permission_args = match permissions {
        Permissions::Skip => agent.chat_skip_permissions_args(),
        Permissions::Ask => agent.chat_ask_permissions_args(),
        Permissions::AgentDefault => &[],
    };
    argv.extend(permission_args.iter().map(|a| a.to_string()));
    if let (Agent::Claude, Some(model)) = (agent, model) {
        check_argument(&model)?;
        argv.push("--model".into());
        argv.push(model);
    }
    match (agent, resume) {
        (Agent::Claude, Some(session_id)) => {
            crate::claude_sessions::check_session_id(&session_id)?;
            argv.push("--resume".into());
            argv.push(session_id);
        }
        _ => {}
    }
    Ok(argv)
}

// MCP tools run outside Codex's sandbox. Overrides are merged into the config, so the servers can only be
// turned off by name (codex 0.180). What this misses, the frontend still finds (requireNoMcpTools) and
// does not start the thread
const CODEX_WITHOUT_MCP: &str = concat!(
    "names=$(sed -n 's/^[[:space:]]*\\[mcp_servers\\.\\([A-Za-z0-9_-]*\\)\\][[:space:]]*$/\\1/p' ",
    "\"${CODEX_HOME:-$HOME/.codex}/config.toml\" 2>/dev/null | sort -u)\n",
    "for n in $names; do set -- \"$@\" -c \"mcp_servers.$n.enabled=false\"; done\n",
    "exec \"$@\" --disable apps --disable plugins --disable remote_plugin",
);

// What keeps a read-only sub-agent from changing files. An agent that cannot be kept from it is refused
fn read_only_argv(agent: Agent, local: bool, mut argv: Vec<String>) -> Result<Vec<String>, String> {
    match agent {
        // It keeps the edit tools away; Bash still asks by the user's own rules
        Agent::Claude => argv.extend(["--disallowedTools".into(), "Edit,Write,NotebookEdit".into()]),
        // The read-only sandbox itself is set in thread/start, sent by the frontend.
        // Windows has no sh here; there the frontend refuses when a server is configured
        Agent::Codex if !(local && cfg!(windows)) => {
            argv = ["sh", "-c", CODEX_WITHOUT_MCP, "sh"].map(String::from).into_iter().chain(argv).collect();
        }
        Agent::Codex => {}
        _ => return Err("Read-only sub-agents are only available for Claude and Codex".into()),
    }
    Ok(argv)
}

// The app's tools are an `sdk` MCP server: Claude Code sends its calls over stdout instead of starting
// a process. Only that server's tools run without a permission prompt
fn claude_project_args(project: &ProjectRequest) -> Result<Vec<String>, String> {
    let name = &project.tool_server;
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Err("Invalid tool server name".into());
    }
    let instructions = project.instructions.trim();
    if instructions.is_empty() || instructions.starts_with('-') || instructions.contains('\0') {
        return Err("Invalid project instructions".into());
    }
    // An npm-installed claude is a .cmd on Windows, and cmd.exe takes no newline in an argument
    let instructions = if cfg!(windows) { instructions.replace(['\r', '\n'], " ") } else { instructions.to_string() };
    let servers = serde_json::json!({ "mcpServers": { name.as_str(): { "type": "sdk", "name": name } } });
    // --mcp-config and --allowedTools take several values, so an option must follow each of them
    Ok(vec![
        "--mcp-config".into(),
        servers.to_string(),
        "--allowedTools".into(),
        format!("mcp__{name}"),
        "--append-system-prompt".into(),
        instructions,
    ])
}

// A value placed in the startup arguments. A value starting with `-` would be read as an option, so
// it is refused. The refused value is not included in the error (so that an API key or the like
// entered by mistake is not shown on screen as is)
fn check_argument(value: &str) -> Result<(), String> {
    if value.starts_with('-') || value.chars().any(char::is_control) {
        return Err("Invalid model name: it must not start with '-' or contain control characters".to_string());
    }
    Ok(())
}

// Writes one JSON line to stdin (the frontend builds the JSON)
#[tauri::command]
pub async fn agent_write(id: u32, line: String, app_handle: AppHandle) -> Result<(), String> {
    let stdin = {
        let state = app_handle.state::<AgentState>();
        let processes = state.processes.lock().unwrap();
        processes
            .map
            .get(&id)
            .map(|p| Arc::clone(&p.stdin))
            .ok_or(format!("Agent process {} not found", id))?
    };

    let mut stdin = stdin.lock().unwrap();
    stdin
        .write_all(format!("{}\n", line).as_bytes())
        .and_then(|_| stdin.flush())
        .map_err(|e| format!("Failed to write to the agent: {}", e))
}

// agent_exit is not sent for a process stopped here, so the side that stopped it (the frontend)
// updates its own state
#[tauri::command]
pub async fn agent_stop(id: u32, app_handle: AppHandle) -> Result<(), String> {
    let state = app_handle.state::<AgentState>();
    let mut processes = state.processes.lock().unwrap();
    if let Some(process) = processes.map.remove(&id) {
        terminate(&mut processes, process);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agent_argv_adds_skip_permissions_arguments_of_each_agent() {
        // Arrange / Act
        let claude = agent_argv(Agent::Claude, false, Permissions::Skip, Some("opus".into()), None).unwrap();
        let codex = agent_argv(Agent::Codex, false, Permissions::Skip, None, None).unwrap();
        let plain_claude = agent_argv(Agent::Claude, false, Permissions::AgentDefault, None, None).unwrap();
        let plain_codex = agent_argv(Agent::Codex, false, Permissions::AgentDefault, None, None).unwrap();

        // Assert: a flag for Claude, an app-server config override for Codex. --model comes after
        // it
        assert!(claude.contains(&"--dangerously-skip-permissions".to_string()));
        assert_eq!(&claude[claude.len() - 2..], ["--model", "opus"]);
        assert_eq!(
            codex,
            ["codex", "app-server", "-c", "approval_policy=\"never\"", "-c", "sandbox_mode=\"danger-full-access\""]
        );
        assert!(!plain_claude.iter().any(|a| a.contains("dangerously")));
        assert_eq!(plain_codex, ["codex", "app-server"]);
        assert!(agent_argv(Agent::Shell, false, Permissions::Skip, None, None).is_err());
    }

    #[test]
    fn a_tab_that_asks_overrides_a_target_that_skips_permissions() {
        // Arrange
        let target = Target { skip_permissions: true, ..Target::local(None) };

        // Act
        let claude = agent_argv(Agent::Claude, false, Permissions::of(&target, true), None, Some("abc".into())).unwrap();
        let codex = agent_argv(Agent::Codex, false, Permissions::of(&target, true), None, None).unwrap();

        // Assert
        assert!(!claude.iter().any(|a| a.contains("dangerously")));
        assert_eq!(&claude[claude.len() - 4..], ["--permission-mode", "default", "--resume", "abc"]);
        assert_eq!(codex, ["codex", "app-server", "-c", "approval_policy=\"on-request\"", "-c", "sandbox_mode=\"read-only\""]);
        assert!(matches!(Permissions::of(&target, false), Permissions::Skip));
    }

    #[test]
    fn read_only_is_refused_for_an_agent_that_cannot_be_kept_to_it() {
        let argv = |agent| agent_argv(agent, true, Permissions::AgentDefault, None, None).unwrap();
        let claude = read_only_argv(Agent::Claude, true, argv(Agent::Claude)).unwrap();
        assert_eq!(&claude[claude.len() - 2..], ["--disallowedTools", "Edit,Write,NotebookEdit"]);
        assert!(read_only_argv(Agent::OpenCode, true, argv(Agent::OpenCode)).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_read_only_codex_starts_with_every_configured_mcp_server_off() {
        use std::os::unix::fs::PermissionsExt;
        let directory = std::env::temp_dir().join(format!("beckwell-codex-mcp-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::write(directory.join("config.toml"), "model = \"x\"\n[mcp_servers.one]\ncommand = \"a\"\n[mcp_servers.one.env]\nK = \"v\"\n  [mcp_servers.two-2]\n[other]\n").unwrap();
        std::fs::write(directory.join("my-codex"), "#!/bin/sh\nprintf '%s\\n' \"$@\"\n").unwrap();
        std::fs::set_permissions(directory.join("my-codex"), std::fs::Permissions::from_mode(0o755)).unwrap();
        let argv = read_only_argv(Agent::Codex, true, vec!["my-codex".into(), "app-server".into()]).unwrap();

        let path = format!("{}:/usr/bin:/bin", directory.display());
        let output = std::process::Command::new(&argv[0]).args(&argv[1..]).env("CODEX_HOME", &directory).env("PATH", path).output().unwrap();

        let args = String::from_utf8(output.stdout).unwrap();
        assert_eq!(
            args.lines().collect::<Vec<_>>(),
            ["app-server", "-c", "mcp_servers.one.enabled=false", "-c", "mcp_servers.two-2.enabled=false", "--disable", "apps", "--disable", "plugins", "--disable", "remote_plugin"]
        );
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn claude_project_args_allow_only_the_tools_of_the_app() {
        // Arrange
        let project = |tool_server: &str, instructions: &str| ProjectRequest { tool_server: tool_server.into(), instructions: instructions.into() };

        // Act
        let args = claude_project_args(&project("beckwell_projects", "Line 1")).unwrap();

        // Assert
        assert_eq!(
            args,
            [
                "--mcp-config",
                r#"{"mcpServers":{"beckwell_projects":{"name":"beckwell_projects","type":"sdk"}}}"#,
                "--allowedTools",
                "mcp__beckwell_projects",
                "--append-system-prompt",
                "Line 1"
            ]
        );
        assert!(claude_project_args(&project("x Bash", "a")).is_err());
        assert!(claude_project_args(&project("x", "--dangerously-skip-permissions")).is_err());
        assert!(claude_project_args(&project("x", " ")).is_err());
    }

    // What an ordinary tab runs on a target. Project tabs must not add anything to it
    #[test]
    fn ordinary_remote_tabs_start_with_exactly_these_arguments() {
        let base = ["claude", "-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--include-partial-messages", "--permission-prompt-tool", "stdio"];
        let argv = |agent, permissions, resume: Option<&str>| agent_argv(agent, false, permissions, None, resume.map(String::from)).unwrap();
        assert_eq!(argv(Agent::Claude, Permissions::AgentDefault, None), base);
        assert_eq!(argv(Agent::Claude, Permissions::Skip, None), [&base[..], &["--dangerously-skip-permissions"]].concat());
        // beckwell --target NAME --resume ID --ask-permissions DIRECTORY
        assert_eq!(argv(Agent::Claude, Permissions::Ask, Some("0451bf91")), [&base[..], &["--permission-mode", "default", "--resume", "0451bf91"]].concat());
        assert_eq!(argv(Agent::Codex, Permissions::AgentDefault, Some("0451bf91")), ["codex", "app-server"]);
    }

    #[test]
    fn target_argv_replaces_the_command_and_keeps_the_arguments() {
        let mut target = Target::local(None);
        let argv = |target: &Target, agent| target_argv(target, agent, Permissions::AgentDefault, None, None).unwrap();
        assert_eq!(argv(&target, Agent::OpenCode), ["opencode", "acp"]);

        target.agent_commands = serde_yaml::from_str("opencode: opencode-min").unwrap();

        assert_eq!(argv(&target, Agent::OpenCode), ["opencode-min", "acp"]);
        assert_eq!(argv(&target, Agent::Codex), ["codex", "app-server"]);
    }

    #[test]
    fn agent_argv_starts_opencode_in_acp_mode() {
        // Arrange / Act
        let opencode = agent_argv(Agent::OpenCode, true, Permissions::Skip, Some("openai/gpt-5".into()), Some("ses_1".into())).unwrap();

        // Assert: OpenCode chooses the model and the session to continue with ACP requests, so they
        // are not added to the arguments
        assert_eq!(opencode, ["opencode", "acp"]);
    }

    #[test]
    fn agent_argv_rejects_values_read_as_options() {
        // Arrange / Act / Assert
        assert!(agent_argv(Agent::Claude, false, Permissions::AgentDefault, Some("--api-key=x".into()), None).is_err());
        assert!(agent_argv(Agent::Claude, false, Permissions::AgentDefault, Some("-x".into()), None).is_err());
        assert!(agent_argv(Agent::Claude, false, Permissions::AgentDefault, None, Some("--fork".into())).is_err());
    }

    #[test]
    fn agent_argv_enables_claude_in_chrome_only_for_local_claude() {
        // Arrange / Act
        let local_claude = agent_argv(Agent::Claude, true, Permissions::AgentDefault, None, None).unwrap();
        let remote_claude = agent_argv(Agent::Claude, false, Permissions::AgentDefault, None, None).unwrap();
        let local_codex = agent_argv(Agent::Codex, true, Permissions::AgentDefault, None, None).unwrap();

        // Assert
        assert!(local_claude.contains(&"--chrome".to_string()));
        assert!(!remote_claude.contains(&"--chrome".to_string()));
        assert!(!local_codex.contains(&"--chrome".to_string()));
    }
}
