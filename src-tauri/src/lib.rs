use portable_pty::{Child, MasterPty, PtySize};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::mpsc::{self, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use tauri::menu::{MenuBuilder, MenuItemBuilder, SubmenuBuilder};
use tauri::{AppHandle, Emitter, Manager};

mod about;
mod agent_process;
mod attachments;
mod avatar;
mod cli;
mod claude_sandbox;
mod claude_sessions;
mod claude_transfer;
mod config_override;
mod crash_log;
mod notices;
mod notify;
mod panes;
mod persistent_session;
mod preview_window;
mod window_size;
mod project_approvals;
mod projects;
#[cfg(target_os = "macos")]
mod quit;
mod session_summaries;
mod settings;
mod tab_state;
mod tab_summary;
mod target;
mod tool_panes;
mod update;

// The PTY of one tab
// master has its own Mutex so the session list lock is not held during resize.
// Input is written by a dedicated thread through a channel (to keep the order it was received in,
// and so that a write that blocks because the child does not read its input does not block a
// tokio worker)
struct PtySession {
    master: Arc<Mutex<Box<dyn MasterPty + Send>>>,
    input_tx: SyncSender<Vec<u8>>,
    child: Box<dyn Child + Send + Sync>,
    // Whether it is a local shell (a remote child is the local ssh / kubectl, whose cwd means
    // nothing)
    local: bool,
}

// State of all sessions. It is kept in one Mutex so that reset_shells' "empty the list and advance
// the generation" and start_shell's "register if the generation has not changed" are atomic
#[derive(Default)]
struct Sessions {
    map: HashMap<u32, PtySession>,
    // Advances on every reset_shells. Used to reject a start_shell that completes after the
    // frontend page has been replaced
    generation: u64,
    // The highest ID used so far, so IDs are not reused after a page reload
    highest_tab_id: u32,
}

// Global state (keys are tab IDs assigned by the frontend)
#[derive(Default)]
struct AppState {
    sessions: Mutex<Sessions>,
}

#[derive(Clone, Serialize)]
struct TerminalOutput {
    id: u32,
    data: String,
}

#[derive(Clone, Serialize)]
struct TerminalExit {
    id: u32,
    code: Option<u32>,
}

#[derive(Clone, Serialize)]
struct ResetResult {
    #[serde(rename = "nextTabId")]
    next_tab_id: u32,
    generation: u64,
}

// Limit of the input queue. Keeps memory from growing without bound when pastes are repeated while
// the child does not read its input
const INPUT_QUEUE_CAPACITY: usize = 256;

// The settings file structure
#[derive(Debug, Serialize, Deserialize, Default)]
struct Config {
    #[serde(rename = "startupCommand")]
    startup_command: Option<String>,
    // The directory where chat tabs start claude
    #[serde(rename = "workingDirectory")]
    working_directory: Option<String>,
    // Commands started in place of claude / codex / opencode on local
    #[serde(rename = "agentCommands", default)]
    agent_commands: target::AgentCommands,
    // Targets other than local (SSH / Kubernetes)
    #[serde(default)]
    targets: Vec<target::TargetConfig>,
    // The tab opened at startup. A local Claude chat if absent
    #[serde(rename = "startupTab")]
    startup_tab: Option<StartupTab>,
    // Automatic tab names and summaries (tab_summary.rs). Disabled by default
    #[serde(rename = "tabSummary", default)]
    tab_summary: tab_summary::TabSummaryConfig,
    // Reopen the tabs from the last exit on the next start (tab_state.rs). Enabled when omitted
    #[serde(rename = "restoreTabs")]
    restore_tabs: Option<bool>,
    // Where the tab bar is
    #[serde(rename = "tabPosition", default)]
    tab_position: TabPosition,
    // Split the tab area into panes by window size (panes.rs)
    #[serde(default)]
    panes: panes::PanesConfig,
    // When the tool panes of a tab open by themselves (tool_panes.rs)
    #[serde(rename = "toolPanes", default)]
    tool_panes: tool_panes::ToolPanesConfig,
    // Which OS notifications chat tabs show (notify.rs)
    #[serde(default)]
    notifications: notify::NotificationsConfig,
    // Where project tabs keep their records (projects.rs)
    #[serde(default)]
    projects: projects::ProjectsConfig,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum TabPosition {
    Top,
    Left,
    // Top, and left while there are too many tabs for the width of the window (the frontend decides)
    #[default]
    Responsive,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StartupTab {
    #[serde(default = "default_target_name")]
    target: String,
    mode: TabMode,
    agent: target::Agent,
    // Open it as a project tab. The frontend ignores it for a combination that has none
    #[serde(default = "default_true")]
    project: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum TabMode {
    Chat,
    Terminal,
}

fn default_true() -> bool {
    true
}

fn default_target_name() -> String {
    target::LOCAL_TARGET.to_string()
}

#[derive(Clone, Serialize)]
struct TargetInfo {
    name: String,
    kind: &'static str,
    // Agents available on this target
    agents: Vec<target::Agent>,
    // A target that starts without permission prompts (the new-tab screen shows the Yolo mark)
    #[serde(rename = "skipPermissions")]
    skip_permissions: bool,
}

#[derive(Clone, Serialize)]
struct TargetList {
    targets: Vec<TargetInfo>,
    // Why the settings file could not be read (then targets is local only), or what is wrong with
    // agentCommands
    error: Option<String>,
}

// Finds the end position that is valid as UTF-8
// Looking from the end of the bytes, returns the end position of the last complete UTF-8 character
fn find_valid_utf8_end(data: &[u8]) -> usize {
    if data.is_empty() {
        return 0;
    }

    // Look at up to 4 bytes from the end (the maximum length of UTF-8)
    let start = data.len().saturating_sub(4);
    let slice = &data[start..];

    // Looking from the end, skip continuation bytes (0x80-0xBF)
    let mut pos = slice.len();
    while pos > 0 {
        let byte = slice[pos - 1];

        // Check whether it is a continuation byte (10xxxxxx)
        if (byte & 0b1100_0000) == 0b1000_0000 {
            pos -= 1;
            continue;
        }

        // Found the leading byte
        // Work out how many bytes are needed
        let required_bytes = if (byte & 0b1000_0000) == 0 {
            1 // 0xxxxxxx: 1-byte character
        } else if (byte & 0b1110_0000) == 0b1100_0000 {
            2 // 110xxxxx: 2-byte character
        } else if (byte & 0b1111_0000) == 0b1110_0000 {
            3 // 1110xxxx: 3-byte character
        } else if (byte & 0b1111_1000) == 0b1111_0000 {
            4 // 11110xxx: 4-byte character
        } else {
            // Invalid byte; cut here
            return start + pos - 1;
        };

        let actual_bytes = slice.len() - (pos - 1);
        if actual_bytes >= required_bytes {
            // The character is complete
            return data.len();
        } else {
            // Incomplete; cut before this leading byte
            return start + pos - 1;
        }
    }

    // If they were all continuation bytes, we would need to look further back, but
    // to be safe, cut before the first 4 bytes
    start
}

// Command that starts a shell
// The ID comes from the frontend so that the frontend can route output events that arrive before
// invoke returns to the tab.
// generation is the value reset_shells returned. Rejects requests from an old page that run after
// the page has been replaced
#[tauri::command]
async fn start_shell(
    id: u32,
    generation: u64,
    target: Option<String>,
    agent: Option<target::Agent>,
    cwd: Option<String>,
    plain: Option<bool>,
    app_handle: AppHandle,
) -> Result<(), String> {
    let state = app_handle.state::<AppState>();

    {
        let mut sessions = state.sessions.lock().unwrap();
        if sessions.generation != generation {
            return Err("Shell list was reset before startup".to_string());
        }
        if sessions.map.contains_key(&id) {
            return Err(format!("Tab {} already exists", id));
        }
        sessions.highest_tab_id = sessions.highest_tab_id.max(id);
    }

    spawn_shell(id, generation, target, agent.unwrap_or(target::Agent::Shell), cwd, plain.unwrap_or(false), &app_handle).await
}

async fn spawn_shell(
    id: u32,
    generation: u64,
    target: Option<String>,
    agent: target::Agent,
    cwd: Option<String>,
    plain: bool,
    app_handle: &AppHandle,
) -> Result<(), String> {
    let state = app_handle.state::<AppState>();

    let (mut target, config) = resolve_target(target.as_deref())?;
    target.check_agent(agent)?;
    let explicit_cwd = cwd.is_some();
    if explicit_cwd {
        target.working_directory = agent_process::resolve_cwd(&target, cwd)?;
    }

    // Initialize the PTY system
    let pty_system = portable_pty::native_pty_system();

    // Set the PTY size (80x24 by default)
    let pty_size = PtySize {
        rows: 24,
        cols: 80,
        pixel_width: 0,
        pixel_height: 0,
    };

    // Create the PTY pair
    let pty_pair = pty_system
        .openpty(pty_size)
        .map_err(|e| format!("Failed to open PTY: {}", e))?;

    // Build the shell command
    let mut cmd = target::pty_command(&target, agent);
    if explicit_cwd && target.is_local() {
        if let Some(directory) = &target.working_directory {
            cmd.cwd(directory);
            cmd.env(target::CWD_ENV, directory);
        }
    }

    // Set environment variables
    cmd.env("TERM", "xterm-256color");
    cmd.env("FORCE_COLOR", "1");
    cmd.env("COLORTERM", "truecolor");

    // Start the child process
    let child = pty_pair
        .slave
        .spawn_command(cmd)
        .map_err(|e| format!("Failed to spawn shell: {}", e))?;

    // Split the writer and the reader
    let writer = pty_pair.master.take_writer().map_err(|e| format!("Failed to get writer: {}", e))?;
    let reader = pty_pair.master.try_clone_reader().map_err(|e| format!("Failed to get reader: {}", e))?;

    let (input_tx, input_rx) = mpsc::sync_channel::<Vec<u8>>(INPUT_QUEUE_CAPACITY);

    // Locally, send the chosen agent's command or startupCommand as the first input
    // Even if the rc ran cd, return to the given cwd before running the command (the directory is
    // passed in an environment variable).
    let restore_cwd = explicit_cwd && target.is_local() && target.working_directory.is_some();
    // plain (sub-terminal) is a plain shell that does not run startupCommand
    let startup_command = if plain { None } else { config.startup_command.as_deref() };
    if let Some(input) = target::pty_initial_input(&target, agent, startup_command, restore_cwd) {
        // PowerShell behind ConPTY expects CR for Enter
        let enter = if cfg!(windows) { "\r" } else { "\n" };
        let _ = input_tx.send(format!("{}{}", input, enter).into_bytes());
    }

    let session = PtySession {
        master: Arc::new(Mutex::new(pty_pair.master)),
        input_tx,
        child,
        local: target.is_local(),
    };

    {
        let mut sessions = state.sessions.lock().unwrap();
        // If reset_shells ran during startup (the page was replaced), no tab shows this shell
        if sessions.generation != generation {
            drop(sessions);
            terminate_session(session);
            return Err("Shell list was reset during startup".to_string());
        }
        sessions.map.insert(id, session);
    }

    // read / write block, so do them on dedicated threads to avoid blocking tokio workers
    let app_handle_clone = app_handle.clone();
    std::thread::spawn(move || read_pty_output(app_handle_clone, id, reader));
    std::thread::spawn(move || write_pty_input(writer, input_rx));

    Ok(())
}

// Writes the input received from the channel to the PTY in order. Ends when the session is removed
// and all senders are closed
fn write_pty_input(mut writer: Box<dyn Write + Send>, input_rx: mpsc::Receiver<Vec<u8>>) {
    for data in input_rx {
        if writer.write_all(&data).and_then(|_| writer.flush()).is_err() {
            break;
        }
    }
}

// Keeps reading the PTY output and sends it to the frontend
fn read_pty_output(app_handle: AppHandle, id: u32, mut reader: Box<dyn Read + Send>) {
    let mut incomplete_utf8 = Vec::new();
    let mut buf = [0u8; 8192];

    loop {
        let n = match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) => {
                eprintln!("Failed to read from PTY: {}", e);
                break;
            }
        };

        // Join with the incomplete bytes from last time
        let mut combined = std::mem::take(&mut incomplete_utf8);
        combined.extend_from_slice(&buf[..n]);

        // Find the part that is valid as UTF-8
        let valid_end = find_valid_utf8_end(&combined);

        // Convert only the valid part into a string
        if valid_end > 0 {
            let data = String::from_utf8_lossy(&combined[..valid_end]).to_string();
            let _ = app_handle.emit("terminal_output", TerminalOutput { id, data });
        }

        // Keep the rest until next time
        incomplete_utf8 = combined[valid_end..].to_vec();

        std::thread::sleep(std::time::Duration::from_millis(10));
    }

    on_shell_exited(&app_handle, id);
}

fn remove_session(app_handle: &AppHandle, id: u32) -> Option<PtySession> {
    let state = app_handle.state::<AppState>();
    let mut sessions = state.sessions.lock().unwrap();
    sessions.map.remove(&id)
}

// Cleanup when a shell exits
fn on_shell_exited(app_handle: &AppHandle, id: u32) {
    // If close_shell already removed it, the frontend has already closed the tab
    let Some(mut session) = remove_session(app_handle, id) else {
        return;
    };

    // The frontend uses the exit code (when a remote connection fails, the tab is kept so the
    // reason can be read)
    let code = session.child.wait().ok().map(|status| status.exit_code());
    let _ = app_handle.emit("terminal_exit", TerminalExit { id, code });
}

// portable-pty's kill waits for exit after SIGHUP, so do it on another thread to avoid making the
// caller wait
fn terminate_session(mut session: PtySession) {
    std::thread::spawn(move || {
        let _ = session.child.kill();
        let _ = session.child.wait();
    });
}

// Close a tab (end its shell)
#[tauri::command]
async fn close_shell(id: u32, app_handle: AppHandle) -> Result<(), String> {
    if let Some(session) = remove_session(&app_handle, id) {
        terminate_session(session);
    }
    Ok(())
}

// The current working directory of a local shell (where it cd'd inside the shell). None for remote
// shells or when it cannot be read
#[tauri::command]
async fn shell_cwd(id: u32, app_handle: AppHandle) -> Option<String> {
    let pid = {
        let state = app_handle.state::<AppState>();
        let sessions = state.sessions.lock().unwrap();
        let session = sessions.map.get(&id)?;
        if !session.local {
            return None;
        }
        session.child.process_id()?
    };
    tauri::async_runtime::spawn_blocking(move || process_cwd(pid)).await.ok().flatten()
}

// macOS has no /proc, so read it with proc_pidinfo (lsof, in an app started from the GUI, has no
// LANG and escapes non-ASCII characters as \xNN)
#[cfg(target_os = "macos")]
fn process_cwd(pid: u32) -> Option<String> {
    use std::os::unix::ffi::OsStrExt;
    let mut info: libc::proc_vnodepathinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_vnodepathinfo>() as libc::c_int;
    let written = unsafe {
        libc::proc_pidinfo(pid as libc::c_int, libc::PROC_PIDVNODEPATHINFO, 0, &mut info as *mut _ as *mut libc::c_void, size)
    };
    if written != size {
        return None;
    }
    let path = &info.pvi_cdir.vip_path;
    let bytes = unsafe { std::slice::from_raw_parts(path.as_ptr() as *const u8, std::mem::size_of_val(path)) };
    let end = bytes.iter().position(|&b| b == 0)?;
    (end > 0).then(|| std::path::Path::new(std::ffi::OsStr::from_bytes(&bytes[..end])).to_string_lossy().into_owned())
}

#[cfg(not(any(target_os = "macos", windows)))]
fn process_cwd(pid: u32) -> Option<String> {
    std::fs::read_link(format!("/proc/{}/cwd", pid)).ok().map(|path| path.to_string_lossy().into_owned())
}

// On Windows there is no public API to read another process's working directory
#[cfg(windows)]
fn process_cwd(_pid: u32) -> Option<String> {
    None
}

// Hides the app (the window's close button, and Cmd+W when there are no tabs). Tab processes keep
// running.
// Outside macOS there is no way to hide an app. Hiding the window would also leave nothing like
// the Dock to get back to it, so minimize it and keep it in the taskbar
fn hide_application(app_handle: &AppHandle) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        app_handle.hide().map_err(|e| e.to_string())
    }
    #[cfg(not(target_os = "macos"))]
    {
        match app_handle.get_webview_window("main") {
            Some(window) => window.minimize().map_err(|e| e.to_string()),
            None => Ok(()),
        }
    }
}

// Called by Cmd+W when there are no tabs
#[tauri::command]
async fn hide_app(app_handle: AppHandle) -> Result<(), String> {
    hide_application(&app_handle)
}

// Called when the frontend initializes. Across a page reload (dev dependency optimization or HMR),
// shells started by the previous page remain, and no tab shows their output any more, so end them.
// Returns the next tab ID that may be used (IDs are not reused, so output from leftover shells does
// not mix into new tabs) and the generation number to pass to later start_shell calls
#[tauri::command]
async fn reset_shells(app_handle: AppHandle) -> Result<ResetResult, String> {
    let state = app_handle.state::<AppState>();
    let (orphans, result) = {
        let mut sessions = state.sessions.lock().unwrap();
        sessions.generation += 1;
        let orphans: Vec<PtySession> = sessions.map.drain().map(|(_, session)| session).collect();
        let result = ResetResult {
            next_tab_id: sessions.highest_tab_id + 1,
            generation: sessions.generation,
        };
        (orphans, result)
    };

    for session in orphans {
        terminate_session(session);
    }

    Ok(result)
}

// Sends terminal input to the PTY (it only queues it for the writer thread, so it does not block).
// Input for an unregistered tab is an Err, so the frontend does not silently lose input
#[tauri::command]
async fn terminal_input(id: u32, data: String, app_handle: AppHandle) -> Result<(), String> {
    let state = app_handle.state::<AppState>();
    let sessions = state.sessions.lock().unwrap();
    let session = sessions
        .map
        .get(&id)
        .ok_or_else(|| format!("Tab {} is not running", id))?;

    session.input_tx.try_send(data.into_bytes()).map_err(|e| match e {
        TrySendError::Full(_) => "PTY input queue is full (the shell is not reading input)".to_string(),
        TrySendError::Disconnected(_) => "PTY writer thread has stopped".to_string(),
    })
}

// Resize the terminal
#[tauri::command]
async fn terminal_resize(id: u32, cols: u16, rows: u16, app_handle: AppHandle) -> Result<(), String> {
    let master = {
        let state = app_handle.state::<AppState>();
        let sessions = state.sessions.lock().unwrap();
        sessions.map.get(&id).map(|session| Arc::clone(&session.master))
    };

    if let Some(master) = master {
        let master = master.lock().unwrap();
        let size = PtySize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        };
        master
            .resize(size)
            .map_err(|e| format!("Failed to resize PTY: {}", e))?;
    }

    Ok(())
}

// Builds the native menu
// Cmd+W in Tauri's standard menu is "Close Window" and is handled before the WebView, so the tab
// shortcuts are defined as menu accelerators
fn build_menu(app: &tauri::App) -> tauri::Result<tauri::menu::Menu<tauri::Wry>> {
    // Outside macOS, Ctrl+T / Ctrl+W are used by the terminal's shell (readline), so add Shift to
    // the keys
    let mac = cfg!(target_os = "macos");
    let new_tab = MenuItemBuilder::with_id("new_tab", "New Tab")
        .accelerator(if mac { "Cmd+T" } else { "Ctrl+Shift+T" })
        .build(app)?;
    let new_terminal_tab = MenuItemBuilder::with_id("new_terminal_tab", "New Terminal Tab")
        .accelerator(if mac { "Cmd+Shift+T" } else { "Ctrl+Shift+N" })
        .build(app)?;
    let close_tab = MenuItemBuilder::with_id("close_tab", "Close Tab")
        .accelerator(if mac { "Cmd+W" } else { "Ctrl+Shift+W" })
        .build(app)?;
    // Ctrl+D ends the shell
    let toggle_terminal = MenuItemBuilder::with_id("toggle_terminal", "Show/Hide Terminal Pane")
        .accelerator(if mac { "Cmd+D" } else { "Ctrl+Shift+D" })
        .build(app)?;
    let next_tab = MenuItemBuilder::with_id("next_tab", "Show Next Tab")
        .accelerator("CmdOrCtrl+Shift+]")
        .build(app)?;
    let prev_tab = MenuItemBuilder::with_id("prev_tab", "Show Previous Tab")
        .accelerator("CmdOrCtrl+Shift+[")
        .build(app)?;

    // The settings form (CYBERNEURA-DEV-1302). Cmd+, is the usual key for Settings on macOS
    let open_settings = MenuItemBuilder::with_id("open_settings", "Settings…")
        .accelerator("CmdOrCtrl+,")
        .build(app)?;

    let open_about = MenuItemBuilder::with_id("open_about", "About Beckwell").build(app)?;
    // The licenses of the bundled third-party code (THIRD-PARTY-NOTICES.txt), shown in the page's
    // LicensesModal.svelte. The app menu is built on Windows too, so it is reachable there as well
    let open_licenses = MenuItemBuilder::with_id("open_licenses", "Third-Party Licenses").build(app)?;

    let app_menu = SubmenuBuilder::new(app, "Beckwell")
        // macOS's standard About panel can only show one line, "Version X (Y)", with no room for a
        // second line with the build date, so open the frontend's About screen (AboutModal.svelte)
        // (CYBERNEURA-DEV-1460)
        .item(&open_about)
        .item(&open_licenses)
        .item(&update::menu_item(app)?)
        .separator()
        .item(&open_settings)
        .separator();
    // The CLI symlink, Services and hide-app items are macOS ones
    #[cfg(target_os = "macos")]
    let app_menu = app_menu
        .item(&MenuItemBuilder::with_id("install_cli", "Install beckwell CLI").build(app)?)
        .separator()
        .services()
        .separator()
        .hide()
        .hide_others()
        .show_all()
        .separator();
    // ⌘Q asks first (`quit.rs`): Quit is an item without the shortcut instead of the predefined one
    #[cfg(target_os = "macos")]
    let app_menu = app_menu.item(&quit::menu_item(app)?).build()?;
    #[cfg(not(target_os = "macos"))]
    let app_menu = app_menu.quit().build()?;
    let shell_menu = SubmenuBuilder::new(app, "Shell")
        .item(&new_tab)
        .item(&new_terminal_tab)
        .item(&toggle_terminal)
        .separator()
        .item(&close_tab)
        .build()?;
    let edit_menu = SubmenuBuilder::new(app, "Edit")
        .undo()
        .redo()
        .separator()
        .cut()
        .copy()
        .paste()
        .select_all()
        .build()?;
    let window_menu = SubmenuBuilder::new(app, "Window")
        .minimize()
        .maximize()
        .separator()
        .item(&next_tab)
        .item(&prev_tab)
        .build()?;

    MenuBuilder::new(app)
        .items(&[&app_menu, &shell_menu, &edit_menu, &window_menu])
        .build()
}

// All tab operations are done by the frontend (the frontend holds the tab list)
fn handle_menu_event(app_handle: &AppHandle, event: tauri::menu::MenuEvent) {
    let action = event.id().as_ref();
    #[cfg(target_os = "macos")]
    if action == quit::MENU_ID {
        app_handle.exit(0);
        return;
    }
    if action == update::MENU_ID {
        update::check(app_handle);
        return;
    }
    if action == "install_cli" {
        install_cli(app_handle.clone());
        return;
    }
    if action == "open_about" || action == "open_licenses" {
        // About is shown inside the main window, so show the window first so it is visible even
        // when minimized or hidden (the app menu can be chosen even then)
        // Third-Party Licenses is shown in the window too, so it does the same
        #[cfg(target_os = "macos")]
        let _ = app_handle.show();
        if let Some(window) = app_handle.get_webview_window("main") {
            let _ = window.unminimize();
            let _ = window.show();
            let _ = window.set_focus();
        }
    }
    // Cmd+W in a preview window closes that window, not a tab of the main one
    if action == "close_tab" && preview_window::close_focused(app_handle) {
        return;
    }
    // The pane would change in the main window, behind the preview
    if action == "toggle_terminal" && preview_window::focused(app_handle).is_some() {
        return;
    }
    if matches!(
        action,
        "new_tab"
            | "new_terminal_tab"
            | "toggle_terminal"
            | "close_tab"
            | "next_tab"
            | "prev_tab"
            | "open_settings"
            | "open_about"
            | "open_licenses"
    ) {
        let _ = app_handle.emit("menu_action", action);
    }
}

// It may wait for password input, so do not block the thread that handles menu events
fn install_cli(app_handle: AppHandle) {
    use tauri_plugin_dialog::{DialogExt, MessageDialogKind};
    std::thread::spawn(move || {
        let (kind, title, message) = match cli::install_cli() {
            Ok(installed) => (MessageDialogKind::Info, "Installed beckwell CLI", installed),
            Err(e) => (MessageDialogKind::Error, "Failed to install beckwell CLI", e),
        };
        app_handle.dialog().message(message).title(title).kind(kind).show(|_| {});
    });
}

// The window is created hidden, and the frontend shows it after rendering.
// It is shown after a set time so it does not stay hidden if the frontend fails to load
fn show_window_after_timeout(window: tauri::WebviewWindow) {
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(3));
        if !window.is_visible().unwrap_or(true) {
            let _ = window.show();
        }
    });
}

// Location of the settings file. The path in the environment variable BECKWELL_CONFIG if set (to
// try things without rewriting the usual settings).
// None if the home directory is unknown
pub(crate) fn config_path() -> Option<std::path::PathBuf> {
    std::env::var_os("BECKWELL_CONFIG")
        .map(std::path::PathBuf::from)
        .or_else(|| dirs::home_dir().map(|home| home.join(".config").join("beckwell").join("config.yaml")))
}

// Loads the settings file. Defaults when the file is missing or empty.
// If `config_override_command` is set, merges the YAML it outputs (config_override.rs. The result
// is cached, and 1Password authentication happens only the first time). When fetching fails, or the
// merged result cannot be read as settings, it runs with the local config.yaml only (so one value
// from the source does not lose all settings. The reason is shown on the Settings screen)
pub(crate) fn load_config() -> Result<Config, String> {
    let Some(path) = config_path() else {
        return Ok(Config::default());
    };
    if !path.exists() {
        return Ok(Config::default());
    }

    let content = std::fs::read_to_string(&path)
        .map_err(|e| format!("Failed to read {}: {}", path.display(), e))?;
    let local = config_override::parse_mapping(&content, &path.display().to_string())?;
    let command = config_override::override_command(&local)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    if let Some(command) = command {
        match config_override::fetch(&command, &path) {
            Ok(fetched) => {
                let mut merged = local.clone();
                config_override::merge_mapping(&mut merged, &fetched.overrides);
                match parse_config_doc(merged, &path) {
                    Ok(config) => return Ok(config),
                    Err(e) => eprintln!("[config] {e} (ignored the override)"),
                }
            }
            Err(e) => eprintln!("[config] {e} (using config.yaml without the override)"),
        }
    }
    parse_config_doc(local, &path)
}

fn parse_config_doc(
    mut doc: serde_yaml::Mapping,
    path: &std::path::Path,
) -> Result<Config, String> {
    // Already applied (not fetched recursively even if the fetched YAML has it)
    doc.remove(config_override::CONFIG_OVERRIDE_COMMAND_KEY);
    target::drop_removed_agents(&mut doc);
    serde_yaml::from_value::<Config>(serde_yaml::Value::Mapping(doc))
        .map_err(|e| format!("Failed to parse {}: {}", path.display(), e))
}

/// Validates the whole local settings after the change, before saving on the Settings screen.
fn validate_config_doc(doc: &serde_yaml::Mapping) -> Result<(), String> {
    let mut doc = doc.clone();
    doc.remove(config_override::CONFIG_OVERRIDE_COMMAND_KEY);
    target::drop_removed_agents(&mut doc);
    let config = serde_yaml::from_value::<Config>(serde_yaml::Value::Mapping(doc))
        .map_err(|e| format!("The settings are not valid: {e}"))?;
    config.agent_commands.validate("agentCommands")?;
    target::build_targets(&config.targets).map(|_| ())
}

/// What the Settings screen (CYBERNEURA-DEV-1302) shows. Contains no secrets.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SettingsView {
    config_path: String,
    editable: bool,
    readonly_reason: Option<String>,
    has_comments: bool,
    backup_path: String,
    backup_exists: bool,
    local: settings::LocalSettings,
    /// Keys whose values come from config_override_command (read-only in the form)
    overridden: Vec<String>,
    override_error: Option<String>,
    /// config_override_command has not been loaded yet (loading), so items that may be overridden
    /// are locked
    override_pending: bool,
}

/// The override state. When `wait` is false, the command is neither run nor waited for; only the
/// cache is used (so Settings can open even when the command is stuck waiting for authentication,
/// and a broken command can be fixed without running it).
/// If there is no result and the local settings have a command, everything other than the command
/// is locked.
fn settings_override_state(
    local: &serde_yaml::Mapping,
    path: &std::path::Path,
    wait: bool,
) -> (Vec<String>, Option<String>, bool) {
    let command = match config_override::override_command(local) {
        Ok(Some(command)) => command,
        Ok(None) => return (Vec::new(), None, false),
        Err(e) => {
            let keys = settings::OVERRIDE_UNKNOWN_KEYS
                .iter()
                .map(|k| k.to_string())
                .collect();
            return (keys, Some(e), false);
        }
    };
    let result = if wait {
        Some(config_override::fetch_retrying_failure(&command, path))
    } else {
        config_override::cached(&command, path)
    };
    match result {
        Some(Ok(fetched)) => {
            // As in load_config, if the merged result cannot be read as settings, the override is
            // not used (it runs on local settings only). Show that on the screen, and lock, since
            // it is unknown which keys apply
            let mut merged = local.clone();
            config_override::merge_mapping(&mut merged, &fetched.overrides);
            match parse_config_doc(merged, path) {
                Ok(_) => (settings::override_keys(&fetched.overrides), None, false),
                Err(e) => (
                    settings::OVERRIDE_UNKNOWN_KEYS
                        .iter()
                        .map(|k| k.to_string())
                        .collect(),
                    Some(format!("{e} (the override is ignored)")),
                    false,
                ),
            }
        }
        Some(Err(e)) => (
            settings::OVERRIDE_UNKNOWN_KEYS
                .iter()
                .map(|k| k.to_string())
                .collect(),
            Some(e),
            false,
        ),
        None => (
            settings::OVERRIDE_UNKNOWN_KEYS
                .iter()
                .map(|k| k.to_string())
                .collect(),
            None,
            true,
        ),
    }
}

fn read_local_config_text(path: &std::path::Path) -> Result<String, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(format!("Failed to read {}: {}", path.display(), e)),
    }
}

// What the Settings screen shows. Runs config_override_command and waits for it only when
// `load_override` is true
#[tauri::command]
async fn get_settings(load_override: Option<bool>) -> Result<SettingsView, String> {
    let path = config_path().ok_or("Could not find the home directory")?;
    let load_override = load_override.unwrap_or(false);
    tauri::async_runtime::spawn_blocking(move || {
        let text = read_local_config_text(&path)?;
        let target = settings::resolve_write_target(&path).unwrap_or_else(|_| path.clone());
        let backup = settings::backup_path_for(&target);
        let mut view = SettingsView {
            config_path: path.display().to_string(),
            editable: false,
            readonly_reason: None,
            has_comments: settings::has_comments(&text),
            backup_exists: backup.exists(),
            backup_path: backup.display().to_string(),
            local: settings::read_local_settings(&serde_yaml::Mapping::new()),
            overridden: Vec::new(),
            override_error: None,
            override_pending: false,
        };
        match settings::parse_local(&text) {
            Ok(doc) => {
                let (keys, error, pending) = settings_override_state(&doc, &path, load_override);
                view.overridden = keys;
                view.override_error = error;
                view.override_pending = pending;
                view.local = settings::read_local_settings(&doc);
                view.editable = true;
            }
            Err(e) => view.readonly_reason = Some(e),
        }
        Ok(view)
    })
    .await
    .map_err(|e| e.to_string())?
}

// Saves changes from the Settings screen to the local config.yaml. Keys that come from the override
// are rejected.
// Everything from the override check to the save is serialized as one save (so that right after one
// save changes config_override_command, another cannot write override keys based on the old check)
#[tauri::command]
async fn save_settings(
    patch: settings::SettingsPatch,
    allow_drop_comments: bool,
) -> Result<settings::SaveOutcome, String> {
    static SAVE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let path = config_path().ok_or("Could not find the home directory")?;
    tauri::async_runtime::spawn_blocking(move || {
        let _save = SAVE_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        let local = settings::parse_local(&read_local_config_text(&path)?)?;
        // Neither run nor wait for the command (a save that fixes a broken command must not run it)
        let (keys, _, _) = settings_override_state(&local, &path, false);
        let outcome = settings::save_patch(
            &path,
            &patch,
            &keys,
            allow_drop_comments,
            validate_config_doc,
        )?;
        if matches!(outcome, settings::SaveOutcome::Saved { changed: true, .. }) {
            config_override::invalidate();
        }
        Ok(outcome)
    })
    .await
    .map_err(|e| e.to_string())?
}

// Runs config_override_command as a test and returns only the number of values it overrides (not
// the values)
#[tauri::command]
async fn test_config_override_command(command: String) -> Result<usize, String> {
    tauri::async_runtime::spawn_blocking(move || {
        settings::validate_command(&command)?;
        let command = command.trim();
        let yaml =
            config_override::run_override_command(command, std::time::Duration::from_secs(60))?;
        let overrides = config_override::parse_mapping(
            &yaml,
            &format!(
                "{}: {command}",
                config_override::CONFIG_OVERRIDE_COMMAND_KEY
            ),
        )?;
        Ok(config_override::leaf_paths(&overrides).len())
    })
    .await
    .map_err(|e| e.to_string())?
}

// Opens the settings file in the default app / reveals it in Finder. If missing, creates an empty
// file with mode 600
fn ensure_config_file() -> Result<std::path::PathBuf, String> {
    let path = config_path().ok_or("Could not find the home directory")?;
    if !path.exists() {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)
                .map_err(|e| format!("Failed to create {}: {e}", dir.display()))?;
        }
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        match options.open(&path) {
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(format!("Failed to create {}: {e}", path.display())),
        }
    }
    Ok(path)
}

#[tauri::command]
fn open_config_file() -> Result<(), String> {
    let path = ensure_config_file()?;
    tauri_plugin_opener::open_path(&path, None::<&str>)
        .map_err(|e| format!("Failed to open {}: {e}", path.display()))
}

#[tauri::command]
fn reveal_config_file() -> Result<(), String> {
    let path = ensure_config_file()?;
    tauri_plugin_opener::reveal_item_in_dir(&path)
        .map_err(|e| format!("Failed to reveal {}: {e}", path.display()))
}

// Local, with defaults when the settings could not be read. If they set agentCommands, agents are
// refused then (Target::check_agent): the ordinary command may send the code somewhere the wrapper
// does not
fn local_target(loaded: Result<Config, String>, mentions_agent_commands: impl FnOnce() -> bool) -> (target::Target, Config) {
    let (config, error) = match loaded {
        Ok(config) => {
            let error = config.agent_commands.validate("agentCommands").err();
            (config, error)
        }
        Err(e) => (Config::default(), mentions_agent_commands().then(|| format!("agentCommands could not be read. {e}"))),
    };
    let local = target::Target {
        agent_commands: config.agent_commands.clone(),
        agent_commands_error: error,
        ..target::Target::local(config.working_directory.clone())
    };
    (local, config)
}

// Searches the text, because the file may not be readable as YAML
fn config_mentions_agent_commands() -> bool {
    config_path().and_then(|path| std::fs::read(path).ok()).is_some_and(|text| mentions_agent_commands(&String::from_utf8_lossy(&text)))
}

fn mentions_agent_commands(text: &str) -> bool {
    text.lines().any(|line| !line.trim_start().starts_with('#') && line.contains("agentCommands"))
}

// Looks up the target and settings from the target name (local when omitted).
// Local stays usable with defaults even when the settings file cannot be read
fn resolve_target(name: Option<&str>) -> Result<(target::Target, Config), String> {
    let name = name.unwrap_or(target::LOCAL_TARGET);
    if name == target::LOCAL_TARGET {
        return Ok(local_target(load_config(), config_mentions_agent_commands));
    }

    let config = load_config()?;
    let found = target::build_targets(&config.targets)?
        .into_iter()
        .find(|t| t.name == name)
        .ok_or_else(|| format!("Target \"{}\" is not defined in config.yaml", name))?;
    Ok((found, config))
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct StartupSettings {
    // The tab opened at startup. None when there are no settings or they cannot be read (the
    // frontend opens the default tab)
    tab: Option<StartupTab>,
    // Whether to reopen the tabs from the last exit
    restore_tabs: bool,
    // Where the tab bar is. The default when the settings cannot be read
    tab_position: TabPosition,
    // Split panes. The defaults when the settings cannot be read
    panes: panes::PanesConfig,
    // When the tool panes of a tab open by themselves
    tool_panes: tool_panes::ToolPanesConfig,
    // Which OS notifications chat tabs show
    notifications: notify::NotificationsConfig,
}

// Whether tabs reopen at the next start (the same default as get_startup_settings)
fn restore_tabs_enabled() -> bool {
    load_config().map(|config| config.restore_tabs.unwrap_or(true)).unwrap_or(true)
}

// The shells (terminal tabs and sub-terminals) and agents (chat tabs) still running. Both lists
// drop a process when it exits
fn running_sessions(app_handle: &AppHandle) -> update::Running {
    let terminals = app_handle.state::<AppState>().sessions.lock().unwrap().map.len();
    update::Running { agents: agent_process::running_count(app_handle), terminals }
}

// Settings the frontend reads at startup. Defaults when the settings cannot be read
#[tauri::command]
async fn get_startup_settings() -> StartupSettings {
    let config = load_config().unwrap_or_default();
    StartupSettings {
        tab: config.startup_tab,
        restore_tabs: config.restore_tabs.unwrap_or(true),
        tab_position: config.tab_position,
        panes: config.panes,
        tool_panes: config.tool_panes,
        notifications: config.notifications,
    }
}

// The parts of the automatic tab name and summary settings the frontend uses (enabled, how
// summaries are shown, interval).
// Treated as disabled when the settings cannot be read (the new-tab screen shows the reason)
#[tauri::command]
async fn get_tab_summary_config() -> tab_summary::FrontendTabSummary {
    (&load_config().unwrap_or_default().tab_summary).into()
}

// Generates a tab name and summary. content is the tab's recent content cut out by the frontend,
// other_titles the current names of the other tabs.
// The settings are re-read every time (when provider is changed, it applies from the next
// generation without restarting the app)
#[tauri::command]
async fn tab_summary_generate(content: String, other_titles: Vec<String>) -> Result<tab_summary::TabSummary, String> {
    let config = load_config()?;
    tab_summary::generate(&config.tab_summary, &content, &other_titles).await
}

// The list of targets shown on the new-tab screen. Local is always first
#[tauri::command]
async fn get_targets() -> TargetList {
    let local = target::Target::local(None);
    let local = TargetInfo {
        name: local.name,
        kind: "local",
        agents: local.agents,
        skip_permissions: local.skip_permissions,
    };
    let loaded = load_config().and_then(|config| {
        let error = config.agent_commands.validate("agentCommands").err();
        Ok((target::build_targets(&config.targets)?, error))
    });
    match loaded {
        Ok((targets, error)) => TargetList {
            targets: std::iter::once(local)
                .chain(targets.iter().map(|t| TargetInfo {
                    name: t.name.clone(),
                    kind: t.kind(),
                    agents: t.agents.clone(),
                    skip_permissions: t.skip_permissions,
                }))
                .collect(),
            error,
        },
        Err(error) => TargetList {
            targets: vec![local],
            error: Some(error),
        },
    }
}

// Returns a target's avatar as a string to put in an img src. None if not set.
// The frontend passes only the target's name, and the files read are limited to those written in
// config.yaml (avatar.rs)
#[tauri::command]
async fn target_avatar(target: String) -> Result<Option<String>, String> {
    if target == target::LOCAL_TARGET {
        return Ok(None);
    }
    let (found, _) = resolve_target(Some(&target))?;
    match found.avatar {
        Some(avatar) => tauri::async_runtime::spawn_blocking(move || avatar::image_source(&avatar))
            .await
            .map_err(|e| e.to_string())?
            .map(Some),
        None => Ok(None),
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // `beckwell --license` prints and exits before anything else (GUI, single-instance, stdin)
    if cli::license_requested(std::env::args().skip(1)) {
        std::process::exit(cli::print_license());
    }
    if cli::invoked_via_symlink() {
        std::process::exit(cli::run_client());
    }
    crash_log::install();
    // If an instance is already running, single-instance hands these arguments to it, and they are
    // not used here
    let initial_request = cli::request_from_args(std::env::args().skip(1).collect(), None);

    // Register single-instance first (so a second process exits before other plugins are
    // initialized)
    let builder = tauri::Builder::default().plugin(tauri_plugin_single_instance::init(|app, args, cwd| {
        cli::handle_second_instance(app, args, &cwd);
    }));
    // On macOS, notify.rs calls the OS API directly
    #[cfg(not(target_os = "macos"))]
    let builder = builder.plugin(tauri_plugin_notification::init());
    // A document shown in the file explorer (a PDF with a link) must not replace the app's page or load a site in it
    let builder = builder.plugin(tauri::plugin::Builder::<_, ()>::new("stay-in-app").on_navigation(|_, url| is_app_url(url, cfg!(debug_assertions))).build());
    let mut context = tauri::generate_context!();
    window_size::apply(context.config_mut());
    builder
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(AppState::default())
        .manage(cli::CliState::default())
        .manage(window_size::WindowSizeState::default())
        .manage(agent_process::AgentState::default())
        .on_menu_event(handle_menu_event)
        .setup(move |app| {
            if let Some(request) = initial_request {
                cli::push_request(app.handle(), request);
            }
            let menu = build_menu(app)?;
            app.set_menu(menu)?;
            #[cfg(target_os = "macos")]
            quit::watch_command_q(app.handle());
            #[cfg(not(target_os = "macos"))]
            notify::watch_clicks(app.handle());

            // Handle the main window's close event
            let app_handle = app.handle().clone();

            if let Some(window) = app.get_webview_window("main") {
                show_window_after_timeout(window.clone());

                let resized_window = window.clone();
                window.on_window_event(move |event| match event {
                    tauri::WindowEvent::CloseRequested { api, .. } => {
                        // Cancel the close
                        api.prevent_close();

                        let _ = hide_application(&app_handle);

                        println!("App hidden via close button");
                    }
                    tauri::WindowEvent::Resized(size) => window_size::resized(&resized_window, size),
                    _ => {}
                });
            }

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            about::about_info,
            notices::third_party_notices,
            get_settings,
            save_settings,
            test_config_override_command,
            open_config_file,
            reveal_config_file,
            start_shell,
            close_shell,
            shell_cwd,
            hide_app,
            get_targets,
            target_avatar,
            get_startup_settings,
            tab_state::tab_state_load,
            tab_state::tab_state_save,
            session_summaries::session_summaries_load,
            session_summaries::session_summary_save,
            get_tab_summary_config,
            tab_summary_generate,
            cli::take_cli_requests,
            notify::notify_agent,
            reset_shells,
            agent_process::agent_reset,
            agent_process::agent_start,
            agent_process::agent_write,
            agent_process::agent_stop,
            claude_sessions::claude_sessions,
            claude_transfer::claude_session_transfer,
            claude_sandbox::claude_sandbox_status,
            claude_sandbox::claude_sandbox_set,
            persistent_session::persistent_sessions,
            persistent_session::persistent_session_stop,
            projects::projects_prepare,
            projects::project_create,
            projects::project_update_summary,
            projects::project_search,
            projects::project_files,
            projects::project_file_read,
            projects::project_file_open,
            projects::project_file_write,
            projects::project_path,
            projects::project_list,
            preview_window::open_preview_window,
            projects::project_workplace,
            projects::project_folder_allow,
            projects::project_subagent_add,
            projects::project_subagent_report,
            projects::project_subagent_read,
            projects::project_subagent_list,
            attachments::save_attachment,
            attachments::import_attachment,
            terminal_input,
            terminal_resize,
        ])
        .build(context)
        .expect("error while building tauri application")
        .run(|app_handle, event| {
            match event {
                tauri::RunEvent::WindowEvent { label: _, event: _, .. } => {
                    // Window event handling
                }
                #[cfg(target_os = "macos")]
                tauri::RunEvent::Reopen { has_visible_windows: _, .. } => {
                    // Handling of a click on the macOS Dock icon
                    if let Some(webview_window) = app_handle.get_webview_window("main") {
                        let _ = webview_window.unminimize();
                        let _ = webview_window.show();
                        let _ = webview_window.set_focus();
                    }
                }
                tauri::RunEvent::Exit => {
                    window_size::save(app_handle);
                    agent_process::stop_all_and_wait(app_handle);
                    update::relaunch_if_installed(app_handle);
                }
                _ => {}
            }
        });
}

// The pages the WebView may go to: the app itself, and the blobs of previews
fn is_app_url(url: &tauri::Url, dev: bool) -> bool {
    match url.scheme() {
        "tauri" => url.host_str() == Some("localhost"),
        "blob" | "about" => true,
        // Windows serves the app from http(s)://tauri.localhost, and the dev server is on port 1420
        "http" | "https" => match url.host_str() {
            Some("tauri.localhost") => cfg!(windows) && url.port().is_none(),
            Some("localhost") => dev && url.port() == Some(1420),
            _ => false,
        },
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_startup_tab_is_a_project_tab_unless_turned_off() {
        let project = |yaml: &str| serde_yaml::from_str::<super::StartupTab>(yaml).map(|tab| tab.project);
        assert!(project("{mode: chat, agent: claude}").unwrap());
        assert!(!project("{mode: chat, agent: codex, project: false}").unwrap());
        assert!(project("{mode: chat, agent: codex, project: 1}").is_err());
    }

    #[test]
    fn the_webview_stays_in_the_app() {
        let goes = |url: &str, dev| super::is_app_url(&url.parse().unwrap(), dev);
        for url in ["tauri://localhost", "tauri://localhost/index.html", "blob:tauri://localhost/1", "about:blank", "about:srcdoc"] {
            assert!(goes(url, false), "{url}");
        }
        assert!(goes("http://localhost:1420/", true));
        assert_eq!(goes("http://tauri.localhost/", false), cfg!(windows));
        for url in ["https://example.com/", "http://localhost:1420/", "http://tauri.localhost.example.com/", "http://tauri.localhost:8080/", "tauri://example.com/", "file:///etc/hosts", "data:text/html,x"] {
            assert!(!goes(url, false), "{url}");
        }
    }

    #[cfg(unix)]
    use super::process_cwd;

    #[cfg(unix)]
    #[test]
    fn process_cwd_reads_the_working_directory_of_a_running_process() {
        // Arrange: a directory whose name contains non-ASCII characters
        let directory = std::env::temp_dir().canonicalize().unwrap().join(format!("beckwell-cwd-作業-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let mut child = std::process::Command::new("sleep").arg("5").current_dir(&directory).spawn().unwrap();

        // Act
        let cwd = process_cwd(child.id());

        // Assert
        let _ = child.kill();
        let _ = child.wait();
        let _ = std::fs::remove_dir(&directory);
        assert_eq!(cwd.map(std::path::PathBuf::from), Some(directory));
    }

    #[test]
    fn settings_validation_reads_panes_and_refuses_bad_breakpoints() {
        let doc = |yaml: &str| serde_yaml::from_str::<serde_yaml::Mapping>(yaml).unwrap();
        assert!(super::validate_config_doc(&doc("panes:\n  columnBreakpoints: [1100, 1800]\n  rowBreakpoints: []")).is_ok());
        assert!(super::validate_config_doc(&doc("panes:\n  columnBreakpoints: [1800, 1100]")).is_err());
        assert!(super::validate_config_doc(&doc("panes:\n  rowBreakpoints: [0]")).is_err());
        let config = super::parse_config_doc(doc("startupCommand: ls"), std::path::Path::new("config.yaml")).unwrap();
        assert_eq!(config.panes, super::panes::PanesConfig::default());
    }

    #[test]
    fn settings_validation_reads_agent_commands_and_refuses_shell_syntax() {
        let doc = |yaml: &str| serde_yaml::from_str::<serde_yaml::Mapping>(yaml).unwrap();
        assert!(super::validate_config_doc(&doc("agentCommands:\n  opencode: opencode-min")).is_ok());
        assert!(super::validate_config_doc(&doc("agentCommands:\n  opencode: opencode-min; ls")).is_err());
        assert!(super::validate_config_doc(&doc("agentCommands:\n  pi: x")).is_err());
    }

    #[test]
    fn local_never_falls_back_to_the_ordinary_command_when_agent_commands_cannot_be_used() {
        use super::target::Agent;
        // Arrange: resolve what each file gives, as load_config reads it
        let local = |yaml: &str| {
            let loaded = super::config_override::parse_mapping(yaml, "config.yaml")
                .and_then(|doc| super::parse_config_doc(doc, std::path::Path::new("config.yaml")));
            super::local_target(loaded, || super::mentions_agent_commands(yaml)).0
        };

        // Act / Assert
        let good = local("agentCommands:\n  opencode: opencode-min");
        assert!(good.check_agent(Agent::OpenCode).is_ok());
        assert_eq!(good.agent_command(Agent::OpenCode), Some("opencode-min"));
        for wrong in [
            "agentCommands:\n  opencode: a b",
            "agentCommands:\n  opencod: opencode-min",
            "agentCommands:\n  opencode: [opencode-min]",
            "agentCommands:\n  opencode: opencode-min\ntabPosition: bottom",
            "agentCommands:\n  opencode: opencode-min\n bad: [",
        ] {
            assert!(local(wrong).check_agent(Agent::OpenCode).is_err(), "{wrong}");
            assert!(local(wrong).check_agent(Agent::Shell).is_ok(), "{wrong}");
        }
        // Without agentCommands, local keeps working with defaults
        assert!(local("# agentCommands\ntabPosition: bottom").check_agent(Agent::OpenCode).is_ok());
    }

    #[test]
    fn settings_validation_reads_the_tab_position_and_refuses_other_values() {
        let doc = |yaml: &str| serde_yaml::from_str::<serde_yaml::Mapping>(yaml).unwrap();
        let read = |yaml: &str| super::parse_config_doc(doc(yaml), std::path::Path::new("config.yaml")).unwrap().tab_position;
        assert_eq!(read("startupCommand: ls"), super::TabPosition::Responsive);
        assert_eq!(read("tabPosition: top"), super::TabPosition::Top);
        assert_eq!(read("tabPosition: left"), super::TabPosition::Left);
        assert_eq!(read("tabPosition: responsive"), super::TabPosition::Responsive);
        assert!(super::validate_config_doc(&doc("tabPosition: right")).is_err());
    }

    #[test]
    fn settings_validation_reads_notifications_and_refuses_unknown_keys() {
        let doc = |yaml: &str| serde_yaml::from_str::<serde_yaml::Mapping>(yaml).unwrap();
        let read = |yaml: &str| super::parse_config_doc(doc(yaml), std::path::Path::new("config.yaml")).unwrap().notifications;
        assert_eq!(read("startupCommand: ls"), super::notify::NotificationsConfig { waiting: true, finished: true });
        assert_eq!(read("notifications:\n  finished: false"), super::notify::NotificationsConfig { waiting: true, finished: false });
        assert!(super::validate_config_doc(&doc("notifications:\n  finished: sometimes")).is_err());
        assert!(super::validate_config_doc(&doc("notifications:\n  done: true")).is_err());
    }
}
