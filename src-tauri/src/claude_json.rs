// Claude Code を `-p --input-format stream-json --output-format stream-json` で起動し、
// stdin / stdout の JSON 行をフロントと中継する
use serde::Serialize;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder};

pub const JSON_WINDOW_LABEL: &str = "json";

// 終了を促してから強制終了に切り替えるまでの猶予
const EXIT_TIMEOUT: Duration = Duration::from_secs(2);

struct ClaudeProcess {
    child: Child,
    stdin: Arc<Mutex<ChildStdin>>,
}

#[derive(Default)]
struct Processes {
    map: HashMap<u32, ClaudeProcess>,
    // これまでに受け付けた最大の ID。ページを開き直しても ID を再利用しないための下限
    // (再利用すると、前のプロセスの残りイベントが新しいセッションに混ざる)
    highest_id: u32,
    // stop_all のたびに進める。起動処理の途中で stop_all が走ったことを claude_start が検知する
    generation: u64,
}

#[derive(Default)]
pub struct ClaudeState {
    processes: Mutex<Processes>,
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

fn send_sigterm(child: &Child) {
    #[cfg(unix)]
    unsafe {
        libc::kill(child.id() as libc::pid_t, libc::SIGTERM);
    }
    #[cfg(not(unix))]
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

// 子プロセスの終了を待って回収する。猶予内に終わらなければ SIGTERM、それでも終わらなければ SIGKILL する。
// SIGKILL だと claude は実行中のツールのコマンドを止められず、そのコマンドが孤児として残る。
// SIGTERM なら claude が自分で止めてから終了する
fn reap(mut child: Child, mut signaled: bool) -> Option<i32> {
    loop {
        if let Some(status) = wait_exit(&mut child, EXIT_TIMEOUT) {
            return status.code();
        }
        if signaled {
            break;
        }
        send_sigterm(&child);
        signaled = true;
    }
    let _ = child.kill();
    child.wait().ok().and_then(|status| status.code())
}

// 一覧から取り除いたプロセスを終了させる。SIGTERM はこの場で送り、終了待ちは呼び出し元を待たせないよう別スレッドで行う
fn terminate(process: ClaudeProcess) -> JoinHandle<()> {
    send_sigterm(&process.child);
    std::thread::spawn(move || {
        reap(process.child, true);
    })
}

// 残っているプロセスを全て終了させる。戻り値は終了待ちのスレッドと、これまでに使われた最大の ID
fn stop_all(app_handle: &AppHandle) -> (Vec<JoinHandle<()>>, u32) {
    let state = app_handle.state::<ClaudeState>();
    let (drained, highest_id) = {
        let mut processes = state.processes.lock().unwrap();
        processes.generation += 1;
        let drained: Vec<ClaudeProcess> = processes.map.drain().map(|(_, p)| p).collect();
        (drained, processes.highest_id)
    };
    (drained.into_iter().map(terminate).collect(), highest_id)
}

// アプリの終了時に呼ぶ。プロセスが終わる前にアプリが終了すると SIGKILL へのフォールバックが効かないので、終了を待つ
pub fn stop_all_and_wait(app_handle: &AppHandle) {
    let (handles, _) = stop_all(app_handle);
    for handle in handles {
        let _ = handle.join();
    }
}

// フロントの初期化時に呼ぶ。ウィンドウを開き直した時やページの再読み込みで、前のページが起動した
// プロセスが残っていれば終了させる。戻り値はこれまでに使われた最大の ID で、フロントはその次から採番する
#[tauri::command]
pub async fn claude_reset(app_handle: AppHandle) -> u32 {
    stop_all(&app_handle).1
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
    let generation = {
        let mut processes = state.processes.lock().unwrap();
        if id <= processes.highest_id {
            return Err(format!("Claude process ID {} is already used", id));
        }
        processes.highest_id = id;
        processes.generation
    };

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

    // GUI アプリはシェルの PATH を引き継がないので、ログインシェル経由で claude を探させる。
    // exec で置き換えるので、子プロセスの PID は claude 自身を指す (SIGTERM が claude に届く)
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

    let (Some(stdin), Some(stdout), Some(stderr)) =
        (child.stdin.take(), child.stdout.take(), child.stderr.take())
    else {
        reap(child, false);
        return Err("Failed to open the pipes of claude".into());
    };
    let process = ClaudeProcess {
        child,
        stdin: Arc::new(Mutex::new(stdin)),
    };

    {
        let mut processes = state.processes.lock().unwrap();
        if processes.generation != generation {
            // 起動中にウィンドウが閉じられた (またはページが初期化し直された)。登録すると止める人がいなくなる
            drop(processes);
            terminate(process);
            return Err("The Claude client was reset while starting".into());
        }
        processes.map.insert(id, process);
    }

    let app_for_stderr = app_handle.clone();
    std::thread::spawn(move || {
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            let _ = app_for_stderr.emit("claude_stderr", ClaudeLine { id, line });
        }
    });

    let app_for_stdout = app_handle.clone();
    std::thread::spawn(move || {
        let mut reader = BufReader::new(stdout);
        let mut buf = Vec::new();
        loop {
            buf.clear();
            match reader.read_until(b'\n', &mut buf) {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
            // 不正な UTF-8 が 1 行混ざっただけで中継を止めないよう、行ごとに置換して読む
            let line = String::from_utf8_lossy(&buf);
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let _ = app_for_stdout.emit(
                "claude_event",
                ClaudeLine {
                    id,
                    line: line.to_string(),
                },
            );
        }

        // 一覧に無ければ claude_stop / stop_all が取り除き済みで、終了処理もそちらが行う。
        // stdout が閉じても (読み取りエラーでも) プロセスが生きていることがあるので、reap で確実に終わらせる
        let state = app_for_stdout.state::<ClaudeState>();
        let removed = state.processes.lock().unwrap().map.remove(&id);
        if let Some(process) = removed {
            let code = reap(process.child, false);
            let _ = app_for_stdout.emit("claude_exit", ClaudeExit { id, code });
        }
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
            .map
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

// claude_exit は自然終了の時だけ送るので、止めた側 (フロント) が自分で状態を更新する
#[tauri::command]
pub async fn claude_stop(id: u32, app_handle: AppHandle) -> Result<(), String> {
    let state = app_handle.state::<ClaudeState>();
    let removed = state.processes.lock().unwrap().map.remove(&id);
    if let Some(process) = removed {
        terminate(process);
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

    // ウィンドウを閉じると WebView ごと破棄され、フロントの後始末 (onDestroy) には頼れないので、ここで止める
    let app_for_event = app_handle.clone();
    window.on_window_event(move |event| {
        if let tauri::WindowEvent::Destroyed = event {
            stop_all(&app_for_event);
        }
    });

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
