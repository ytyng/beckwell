// チャットタブのバックエンド。Claude Code を `-p --input-format stream-json --output-format stream-json` で起動し、
// stdin / stdout の JSON 行をフロントと中継する
use serde::Serialize;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ExitStatus, Stdio};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};

// 終了を促してから強制終了に切り替えるまでの猶予
const EXIT_TIMEOUT: Duration = Duration::from_secs(2);

struct ClaudeProcess {
    child: Child,
    stdin: Arc<Mutex<ChildStdin>>,
}

#[derive(Default)]
struct Processes {
    map: HashMap<u32, ClaudeProcess>,
    // これまでに受け付けた最大の ID。ページを再読み込みしても ID を再利用しないよう、フロントはこの次から採番する
    // (再利用すると、前のプロセスの残りイベントが新しいセッションに混ざる)
    highest_id: u32,
    // 全終了 (stop_all) のたびに進める。フロントは claude_reset で受け取った世代を claude_start に添える。
    // 再読み込み前のページが送った、処理待ちの claude_start を拒否するため
    generation: u64,
    // 終了待ちのスレッド。アプリの終了時に join して、SIGKILL へのフォールバックまで済ませる
    reaping: Vec<JoinHandle<()>>,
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
    // 起動したディレクトリ。リモートで指定が無い時は None (相手に接続した時のディレクトリで、手元からは分からない)
    cwd: Option<String>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClaudeReset {
    highest_id: u32,
    generation: u64,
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

// SIGTERM を送った後の子プロセスを回収する。猶予内に終わらなければ SIGKILL する。
// SIGKILL だと claude は実行中のツールのコマンドを止められず、そのコマンドが孤児として残る。
// SIGTERM なら claude が自分で止めてから終了するので、先にその機会を与える。
// アプリの終了がこの関数を待つので、どの待ちにも上限を付ける
fn reap(mut child: Child) {
    if wait_exit(&mut child, EXIT_TIMEOUT).is_some() {
        return;
    }
    let _ = child.kill();
    if wait_exit(&mut child, EXIT_TIMEOUT).is_some() {
        return;
    }
    // SIGKILL しても終わらないプロセスに、これ以上できることは無い。呼び出し元は待たせず、回収だけ続ける
    std::thread::spawn(move || {
        let _ = child.wait();
    });
}

// 一覧から取り除いたプロセスを終了させる。SIGTERM はこの場で送り、終了待ちは呼び出し元を待たせないよう別スレッドで行う
fn terminate(processes: &mut Processes, process: ClaudeProcess) {
    send_sigterm(&process.child);
    processes.reaping.retain(|handle| !handle.is_finished());
    processes.reaping.push(std::thread::spawn(move || reap(process.child)));
}

// 残っているプロセスを全て終了させ、世代を進める
fn stop_all(processes: &mut Processes) {
    processes.generation += 1;
    let drained: Vec<ClaudeProcess> = processes.map.drain().map(|(_, p)| p).collect();
    for process in drained {
        terminate(processes, process);
    }
}

// アプリの終了時に呼ぶ。終了待ちのスレッドが残ったままアプリが終了すると SIGKILL へのフォールバックが効かないので、終了を待つ
pub fn stop_all_and_wait(app_handle: &AppHandle) {
    let state = app_handle.state::<ClaudeState>();
    let handles = {
        let mut processes = state.processes.lock().unwrap();
        stop_all(&mut processes);
        std::mem::take(&mut processes.reaping)
    };
    for handle in handles {
        let _ = handle.join();
    }
}

// フロントの初期化時に呼ぶ。ページの再読み込みで、前のページが起動したプロセスが残っていれば終了させる。フロントは highest_id の次から採番し、以後の claude_start に世代を添える
#[tauri::command]
pub async fn claude_reset(app_handle: AppHandle) -> ClaudeReset {
    let state = app_handle.state::<ClaudeState>();
    let mut processes = state.processes.lock().unwrap();
    stop_all(&mut processes);
    ClaudeReset {
        highest_id: processes.highest_id,
        generation: processes.generation,
    }
}

// stdout / stderr を行ごとに読む。不正な UTF-8 が 1 行混ざっただけで中継を止めないよう、行ごとに置換する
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

// Claude Code を起動する。target は接続先の名前 (省略時はローカル)。
// cwd が空なら接続先の workingDirectory。それも無ければ、ローカルはホーム、リモートは接続した時のディレクトリ
#[tauri::command]
pub async fn claude_start(
    id: u32,
    generation: u64,
    target: Option<String>,
    cwd: Option<String>,
    model: Option<String>,
    app_handle: AppHandle,
) -> Result<ClaudeStarted, String> {
    let (target, _config) = super::resolve_target(target.as_deref())?;
    let cwd = cwd
        .filter(|s| !s.trim().is_empty())
        .or_else(|| target.working_directory.clone());
    let cwd = if target.is_local() {
        let cwd = cwd
            .or_else(|| dirs::home_dir().map(|p| p.to_string_lossy().into_owned()))
            .ok_or("Could not determine the working directory")?;
        let cwd = crate::target::expand_home(&cwd);
        if !std::path::Path::new(&cwd).is_dir() {
            return Err(format!("Working directory does not exist: {}", cwd));
        }
        Some(cwd)
    } else {
        // リモートのディレクトリは手元からは確かめられない。無ければ起動用のスクリプトの cd が失敗する
        cwd
    };

    let mut argv: Vec<String> = [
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
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    if let Some(model) = model.filter(|m| !m.trim().is_empty()) {
        argv.push("--model".into());
        argv.push(model);
    }

    let state = app_handle.state::<ClaudeState>();
    // 世代の検査から登録までロックを握り続ける。起動してから登録するまでの間に stop_all
    // (ページの初期化・アプリの終了) が走ると、一覧に無いそのプロセスを止められない
    let (stdout, stderr) = {
        let mut processes = state.processes.lock().unwrap();
        if generation != processes.generation {
            return Err("The Claude client was reset".into());
        }
        if processes.map.contains_key(&id) {
            return Err(format!("Claude process {} already exists", id));
        }
        processes.highest_id = processes.highest_id.max(id);

        // リモートの接続先では、子プロセスは ssh / kubectl になる。それを止めると相手の claude は
        // stdin の EOF を受け取り、実行中のツールを止めてから自分で終了する
        let mut child = crate::target::pipe_command(&target, cwd.as_deref(), &argv)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("Failed to spawn claude: {}", e))?;

        let (Some(stdin), Some(stdout), Some(stderr)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            send_sigterm(&child);
            reap(child);
            return Err("Failed to open the pipes of claude".into());
        };
        processes.map.insert(
            id,
            ClaudeProcess {
                child,
                stdin: Arc::new(Mutex::new(stdin)),
            },
        );
        (stdout, stderr)
    };

    let app_for_stderr = app_handle.clone();
    std::thread::spawn(move || {
        for_each_line(stderr, |line| {
            let _ = app_for_stderr.emit("claude_stderr", ClaudeLine { id, line });
        });
    });

    let app_for_stdout = app_handle.clone();
    std::thread::spawn(move || {
        for_each_line(stdout, |line| {
            let _ = app_for_stdout.emit("claude_event", ClaudeLine { id, line });
        });

        // stdout が閉じても (読み取りエラーでも) プロセスが生きていることがある。終了を確認できるまでは
        // 一覧に残して claude_stop / stop_all から止められるようにし、猶予を過ぎたらここから終了させる
        let state = app_for_stdout.state::<ClaudeState>();
        let deadline = Instant::now() + EXIT_TIMEOUT;
        let code = loop {
            let mut processes = state.processes.lock().unwrap();
            // 一覧に無ければ claude_stop / stop_all が取り除き済みで、終了処理はそちらが行う (claude_exit も送らない)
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

// ここで止めたプロセスには claude_exit を送らないので、止めた側 (フロント) が自分で状態を更新する
#[tauri::command]
pub async fn claude_stop(id: u32, app_handle: AppHandle) -> Result<(), String> {
    let state = app_handle.state::<ClaudeState>();
    let mut processes = state.processes.lock().unwrap();
    if let Some(process) = processes.map.remove(&id) {
        terminate(&mut processes, process);
    }
    Ok(())
}
