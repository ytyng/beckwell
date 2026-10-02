// Claude Code を `-p --input-format stream-json --output-format stream-json` で起動し、
// stdin / stdout の JSON 行をフロントと中継する
use serde::Serialize;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder};

pub const JSON_WINDOW_LABEL: &str = "json";

struct ClaudeProcess {
    child: Child,
    stdin: Arc<Mutex<ChildStdin>>,
}

#[derive(Default)]
pub struct ClaudeState {
    processes: Mutex<HashMap<u32, ClaudeProcess>>,
}

#[derive(Clone, Serialize)]
struct ClaudeLine {
    id: u32,
    line: String,
}

#[derive(Clone, Serialize)]
struct ClaudeExit {
    id: u32,
    code: Option<i32>,
}

#[derive(Clone, Serialize)]
pub struct ClaudeStarted {
    cwd: String,
}

// Claude Code を起動する。cwd が空なら設定ファイルの workingDirectory、無ければホーム
#[tauri::command]
pub async fn claude_start(
    id: u32,
    cwd: Option<String>,
    model: Option<String>,
    app_handle: AppHandle,
) -> Result<ClaudeStarted, String> {
    let state = app_handle.state::<ClaudeState>();
    if state.processes.lock().unwrap().contains_key(&id) {
        return Err(format!("Claude process {} already exists", id));
    }

    let cwd = cwd
        .filter(|s| !s.trim().is_empty())
        .or_else(|| super::load_config().working_directory)
        .or_else(|| dirs::home_dir().map(|p| p.to_string_lossy().into_owned()))
        .ok_or("Could not determine the working directory")?;
    let cwd = shellexpand_home(&cwd);
    if !std::path::Path::new(&cwd).is_dir() {
        return Err(format!("Working directory does not exist: {}", cwd));
    }

    let mut args: Vec<String> = [
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--include-partial-messages",
        "--permission-prompt-tool",
        "stdio",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    if let Some(model) = model.filter(|m| !m.trim().is_empty()) {
        args.push("--model".into());
        args.push(model);
    }

    // GUI アプリはシェルの PATH を引き継がないので、ログインシェル経由で claude を探させる
    let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".to_string());
    let mut child = Command::new(shell)
        .arg("-lc")
        .arg("exec claude \"$@\"")
        .arg("claude")
        .args(&args)
        .current_dir(&cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Failed to spawn claude: {}", e))?;

    let stdin = child.stdin.take().ok_or("Failed to open stdin")?;
    let stdout = child.stdout.take().ok_or("Failed to open stdout")?;
    let stderr = child.stderr.take().ok_or("Failed to open stderr")?;

    state.processes.lock().unwrap().insert(
        id,
        ClaudeProcess {
            child,
            stdin: Arc::new(Mutex::new(stdin)),
        },
    );

    let app_for_stderr = app_handle.clone();
    std::thread::spawn(move || {
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            let _ = app_for_stderr.emit("claude_stderr", ClaudeLine { id, line });
        }
    });

    let app_for_stdout = app_handle.clone();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if line.trim().is_empty() {
                continue;
            }
            let _ = app_for_stdout.emit("claude_event", ClaudeLine { id, line });
        }

        // stdout が閉じた = プロセス終了
        let state = app_for_stdout.state::<ClaudeState>();
        let removed = state.processes.lock().unwrap().remove(&id);
        let code = removed.and_then(|mut p| p.child.wait().ok()).and_then(|s| s.code());
        let _ = app_for_stdout.emit("claude_exit", ClaudeExit { id, code });
    });

    Ok(ClaudeStarted { cwd })
}

// JSON 1 行を stdin に書く (JSON の組み立てはフロントが行う)
#[tauri::command]
pub async fn claude_write(id: u32, line: String, app_handle: AppHandle) -> Result<(), String> {
    let stdin = {
        let state = app_handle.state::<ClaudeState>();
        let processes = state.processes.lock().unwrap();
        processes
            .get(&id)
            .map(|p| Arc::clone(&p.stdin))
            .ok_or(format!("Claude process {} not found", id))?
    };

    let mut stdin = stdin.lock().unwrap();
    stdin
        .write_all(format!("{}\n", line).as_bytes())
        .and_then(|_| stdin.flush())
        .map_err(|e| format!("Failed to write to claude: {}", e))
}

#[tauri::command]
pub async fn claude_stop(id: u32, app_handle: AppHandle) -> Result<(), String> {
    let state = app_handle.state::<ClaudeState>();
    let removed = state.processes.lock().unwrap().remove(&id);
    if let Some(mut process) = removed {
        let _ = process.child.kill();
        let _ = process.child.wait();
    }
    Ok(())
}

pub fn open_json_window(app_handle: &AppHandle) -> tauri::Result<()> {
    if let Some(window) = app_handle.get_webview_window(JSON_WINDOW_LABEL) {
        let _ = window.unminimize();
        let _ = window.show();
        return window.set_focus();
    }

    let window = WebviewWindowBuilder::new(
        app_handle,
        JSON_WINDOW_LABEL,
        WebviewUrl::App("json".into()),
    )
    .title("Claude Client (GUI)")
    .inner_size(900.0, 760.0)
    .theme(Some(tauri::Theme::Dark))
    .background_color(tauri::window::Color(0x23, 0x10, 0x03, 0xff))
    .visible(false)
    .build()?;
    super::show_window_after_timeout(window);
    Ok(())
}

fn shellexpand_home(path: &str) -> String {
    if let Some(rest) = path.strip_prefix("~") {
        if let Some(home) = dirs::home_dir() {
            return format!("{}{}", home.to_string_lossy(), rest);
        }
    }
    path.to_string()
}
