use portable_pty::{Child, CommandBuilder, MasterPty, PtySize};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::mpsc::{self, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use tauri::menu::{MenuBuilder, MenuItemBuilder, SubmenuBuilder};
use tauri::{AppHandle, Emitter, Manager};

mod claude_json;

// タブ 1 つぶんの PTY
// master を個別の Mutex にしているのは、resize の間セッション一覧のロックを握らないため。
// 入力はチャネル経由で専用スレッドが書く (受付順を保証し、子プロセスが入力を読まずに
// 書き込みがブロックしても tokio のワーカーを塞がないため)
struct PtySession {
    master: Arc<Mutex<Box<dyn MasterPty + Send>>>,
    input_tx: SyncSender<Vec<u8>>,
    child: Box<dyn Child + Send + Sync>,
}

// 全セッションの状態。1 つの Mutex にまとめているのは、reset_shells の「一覧を空にして世代を進める」と
// start_shell の「世代が変わっていなければ登録する」を原子的にするため
#[derive(Default)]
struct Sessions {
    map: HashMap<u32, PtySession>,
    // reset_shells のたびに進む。フロントのページが入れ替わった後に完了した start_shell を拒否するのに使う
    generation: u64,
    // spawn 中でまだ map に無いシェルの数。「最後のタブが終了したらアプリを終了」の判定で、
    // 起動中のタブを無視して終了してしまわないために数える。
    // 現在の generation の予約だけを数える (reset_shells で 0 に戻し、古い世代の解放は無視する)
    starting: usize,
    // ページ再読み込み後も ID を再利用しないための、これまでに使われた最大の ID
    highest_tab_id: u32,
}

// グローバルステートの管理 (キーはフロントが採番したタブ ID)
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
}

#[derive(Clone, Serialize)]
struct ResetResult {
    #[serde(rename = "nextTabId")]
    next_tab_id: u32,
    generation: u64,
}

// 入力キューの上限。子プロセスが入力を読まない間に貼り付けを繰り返してもメモリが増え続けないようにする
const INPUT_QUEUE_CAPACITY: usize = 256;

// 設定ファイルの構造体
#[derive(Debug, Serialize, Deserialize, Default)]
struct Config {
    #[serde(rename = "startupCommand")]
    startup_command: Option<String>,
    // JSON クライアントで claude を起動するディレクトリ
    #[serde(rename = "workingDirectory")]
    working_directory: Option<String>,
}

// UTF-8として有効な終端位置を見つける
// バイト列の後ろから見て、最後の完全なUTF-8文字の終端位置を返す
fn find_valid_utf8_end(data: &[u8]) -> usize {
    if data.is_empty() {
        return 0;
    }

    // 後ろから最大4バイトまで見る (UTF-8の最大長)
    let start = data.len().saturating_sub(4);
    let slice = &data[start..];

    // 後ろから見て、継続バイト(0x80-0xBF)をスキップ
    let mut pos = slice.len();
    while pos > 0 {
        let byte = slice[pos - 1];

        // 継続バイト(10xxxxxx)かチェック
        if (byte & 0b1100_0000) == 0b1000_0000 {
            pos -= 1;
            continue;
        }

        // 開始バイトを見つけた
        // 必要なバイト数を計算
        let required_bytes = if (byte & 0b1000_0000) == 0 {
            1 // 0xxxxxxx: 1バイト文字
        } else if (byte & 0b1110_0000) == 0b1100_0000 {
            2 // 110xxxxx: 2バイト文字
        } else if (byte & 0b1111_0000) == 0b1110_0000 {
            3 // 1110xxxx: 3バイト文字
        } else if (byte & 0b1111_1000) == 0b1111_0000 {
            4 // 11110xxx: 4バイト文字
        } else {
            // 無効なバイト、ここで切る
            return start + pos - 1;
        };

        let actual_bytes = slice.len() - (pos - 1);
        if actual_bytes >= required_bytes {
            // 完全な文字が揃っている
            return data.len();
        } else {
            // 未完了、この開始バイトの前で切る
            return start + pos - 1;
        }
    }

    // 全て継続バイトだった場合、さらに前を見る必要があるが、
    // 安全のため、最初の4バイトの前で切る
    start
}

// シェルを起動するコマンド
// ID をフロントから受け取るのは、invoke が返る前に届く出力イベントを
// フロントがタブに振り分けられるようにするため。
// generation は reset_shells が返した値。ページが入れ替わった後に実行された古いページの要求を拒否する
#[tauri::command]
async fn start_shell(id: u32, generation: u64, app_handle: AppHandle) -> Result<(), String> {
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
        sessions.starting += 1;
    }

    let result = spawn_shell(id, generation, &app_handle).await;

    // 成否にかかわらず起動中カウントを戻す (成功時は map に入っているので二重には数えない)。
    // 予約した世代が reset_shells で終わっていればカウントは既に 0 に戻されているので触らない
    let remaining = {
        let mut sessions = state.sessions.lock().unwrap();
        if sessions.generation != generation {
            None
        } else {
            sessions.starting -= 1;
            Some(sessions.map.len() + sessions.starting)
        }
    };

    // 起動の予約中に最後のシェルが終了していると on_shell_exited は終了を見送っているので、ここで判定し直す。
    // 起動に失敗した時は終了しない (「+」で再試行できるようウィンドウを残す)
    if result.is_ok() && remaining == Some(0) {
        app_handle.exit(0);
    }
    result
}

async fn spawn_shell(id: u32, generation: u64, app_handle: &AppHandle) -> Result<(), String> {
    let state = app_handle.state::<AppState>();

    // 設定ファイルを読み込み
    let config = load_config();

    // PTY システムを初期化
    let pty_system = portable_pty::native_pty_system();

    // PTY のサイズを設定 (80x24 がデフォルト)
    let pty_size = PtySize {
        rows: 24,
        cols: 80,
        pixel_width: 0,
        pixel_height: 0,
    };

    // PTY ペアを作成
    let pty_pair = pty_system
        .openpty(pty_size)
        .map_err(|e| format!("Failed to open PTY: {}", e))?;

    // シェルコマンドを構築
    let mut cmd = CommandBuilder::new(std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".to_string()));
    cmd.arg("-l");
    cmd.arg("-i");

    // 環境変数を設定
    cmd.env("TERM", "xterm-256color");
    cmd.env("FORCE_COLOR", "1");
    cmd.env("COLORTERM", "truecolor");

    // 子プロセスを起動
    let child = pty_pair
        .slave
        .spawn_command(cmd)
        .map_err(|e| format!("Failed to spawn shell: {}", e))?;

    // ライターとリーダーを分離
    let writer = pty_pair.master.take_writer().map_err(|e| format!("Failed to get writer: {}", e))?;
    let reader = pty_pair.master.try_clone_reader().map_err(|e| format!("Failed to get reader: {}", e))?;

    let (input_tx, input_rx) = mpsc::sync_channel::<Vec<u8>>(INPUT_QUEUE_CAPACITY);

    // startupCommand があれば最初の入力として送る
    if let Some(startup_command) = config.startup_command {
        let _ = input_tx.send(format!("{}\n", startup_command).into_bytes());
    }

    let session = PtySession {
        master: Arc::new(Mutex::new(pty_pair.master)),
        input_tx,
        child,
    };

    {
        let mut sessions = state.sessions.lock().unwrap();
        // 起動中に reset_shells が走った (ページが入れ替わった) 場合、このシェルを表示するタブは無い
        if sessions.generation != generation {
            drop(sessions);
            terminate_session(session);
            return Err("Shell list was reset during startup".to_string());
        }
        sessions.map.insert(id, session);
    }

    // read / write はブロッキングなので、tokio のワーカーを塞がないよう専用スレッドで行う
    let app_handle_clone = app_handle.clone();
    std::thread::spawn(move || read_pty_output(app_handle_clone, id, reader));
    std::thread::spawn(move || write_pty_input(writer, input_rx));

    Ok(())
}

// チャネルから受け取った入力を順番に PTY へ書く。セッションが削除され送信側が全て閉じると終了する
fn write_pty_input(mut writer: Box<dyn Write + Send>, input_rx: mpsc::Receiver<Vec<u8>>) {
    for data in input_rx {
        if writer.write_all(&data).and_then(|_| writer.flush()).is_err() {
            break;
        }
    }
}

// PTY の出力を読み続け、フロントに送る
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

        // 前回の未完了バイト列と結合
        let mut combined = std::mem::take(&mut incomplete_utf8);
        combined.extend_from_slice(&buf[..n]);

        // UTF-8として有効な部分を見つける
        let valid_end = find_valid_utf8_end(&combined);

        // 有効な部分だけを文字列に変換
        if valid_end > 0 {
            let data = String::from_utf8_lossy(&combined[..valid_end]).to_string();
            let _ = app_handle.emit("terminal_output", TerminalOutput { id, data });
        }

        // 残りを次回まで保持
        incomplete_utf8 = combined[valid_end..].to_vec();

        std::thread::sleep(std::time::Duration::from_millis(10));
    }

    on_shell_exited(&app_handle, id);
}

// セッションを一覧から取り除く。戻り値は取り除いたセッションと、それが最後 (起動中も含めて 0 になった) かどうか。
// 「最後のシェルが無くなったらアプリを終了」の判定は、取り除く経路 (自然終了 / close_shell) が
// 同時に走っても取りこぼさないよう、ここで一元的に行う
fn remove_session(app_handle: &AppHandle, id: u32) -> (Option<PtySession>, bool) {
    let state = app_handle.state::<AppState>();
    let mut sessions = state.sessions.lock().unwrap();
    let removed = sessions.map.remove(&id);
    let was_last = removed.is_some() && sessions.map.len() + sessions.starting == 0;
    (removed, was_last)
}

// シェルが終了した時の後始末
fn on_shell_exited(app_handle: &AppHandle, id: u32) {
    let (removed, was_last) = remove_session(app_handle, id);

    // close_shell で取り除き済みなら、フロントは既にタブを閉じている
    let Some(mut session) = removed else {
        return;
    };

    if was_last {
        // 最後のタブのシェルが終了した場合、アプリを正規手順で終了
        app_handle.exit(0);
        return;
    }

    let _ = app_handle.emit("terminal_exit", TerminalExit { id });
    let _ = session.child.wait();
}

// portable-pty の kill は SIGHUP 後に終了を待つので、呼び出し元を待たせないよう別スレッドで行う
fn terminate_session(mut session: PtySession) {
    std::thread::spawn(move || {
        let _ = session.child.kill();
        let _ = session.child.wait();
    });
}

// タブを閉じる (シェルを終了させる)
// フロントは最後の 1 つを閉じさせないが、別のシェルの自然終了と同時だと最後になり得るので、その時はアプリを終了する
#[tauri::command]
async fn close_shell(id: u32, app_handle: AppHandle) -> Result<(), String> {
    let (removed, was_last) = remove_session(&app_handle, id);

    if let Some(session) = removed {
        terminate_session(session);
    }
    if was_last {
        app_handle.exit(0);
    }

    Ok(())
}

// フロントの初期化時に呼ぶ。ページの再読み込み (dev の依存最適化や HMR) をまたぐと、
// 前のページが起動したシェルが残り、その出力を表示するタブはもう無いので終了させる。
// 戻り値は次に使ってよいタブ ID (残っていたシェルの出力が新しいタブに混ざらないよう、ID は再利用しない) と、
// 以後の start_shell に添える世代番号
#[tauri::command]
async fn reset_shells(app_handle: AppHandle) -> Result<ResetResult, String> {
    let state = app_handle.state::<AppState>();
    let (orphans, result) = {
        let mut sessions = state.sessions.lock().unwrap();
        sessions.generation += 1;
        // 前の世代の起動予約はこのページには関係ないので数えない
        sessions.starting = 0;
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

// ターミナルの入力を PTY に送信 (書き込みスレッドのキューに積むだけなのでブロックしない)。
// 未登録のタブ宛ては Err にして、フロントが入力を黙って失わないようにする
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

// ターミナルのリサイズ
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

// ネイティブメニューを構築する
// Tauri 標準メニューの Cmd+W は「ウィンドウを閉じる」で、WebView より先に処理されてしまうため、
// タブ操作のショートカットはメニューのアクセラレータとして定義する
fn build_menu(app: &tauri::App) -> tauri::Result<tauri::menu::Menu<tauri::Wry>> {
    let new_tab = MenuItemBuilder::with_id("new_tab", "New Tab")
        .accelerator("CmdOrCtrl+T")
        .build(app)?;
    let close_tab = MenuItemBuilder::with_id("close_tab", "Close Tab")
        .accelerator("CmdOrCtrl+W")
        .build(app)?;
    let next_tab = MenuItemBuilder::with_id("next_tab", "Show Next Tab")
        .accelerator("CmdOrCtrl+Shift+]")
        .build(app)?;
    let prev_tab = MenuItemBuilder::with_id("prev_tab", "Show Previous Tab")
        .accelerator("CmdOrCtrl+Shift+[")
        .build(app)?;
    let json_client = MenuItemBuilder::with_id("json_client", "Claude Client (GUI)")
        .accelerator("CmdOrCtrl+J")
        .build(app)?;

    let app_menu = SubmenuBuilder::new(app, "cli-agent-chat")
        .about(None)
        .separator()
        .services()
        .separator()
        .hide()
        .hide_others()
        .show_all()
        .separator()
        .quit()
        .build()?;
    let shell_menu = SubmenuBuilder::new(app, "Shell")
        .item(&new_tab)
        .item(&close_tab)
        .separator()
        .item(&json_client)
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

// フォーカス中の、メインウィンドウ以外のウィンドウ (JSON クライアント)
fn focused_sub_window(app_handle: &AppHandle) -> Option<tauri::WebviewWindow> {
    app_handle
        .webview_windows()
        .into_iter()
        .find(|(label, w)| label != "main" && w.is_focused().unwrap_or(false))
        .map(|(_, window)| window)
}

fn handle_menu_event(app_handle: &AppHandle, event: tauri::menu::MenuEvent) {
    let action = event.id().as_ref();
    match action {
        "json_client" => {
            if let Err(e) = claude_json::open_json_window(app_handle) {
                eprintln!("Failed to open JSON client window: {}", e);
            }
        }
        "close_tab" => {
            if let Some(window) = focused_sub_window(app_handle) {
                let _ = window.close();
                return;
            }

            let tab_count = {
                let state = app_handle.state::<AppState>();
                let sessions = state.sessions.lock().unwrap();
                sessions.map.len() + sessions.starting
            };
            if tab_count <= 1 {
                // 最後のタブは閉じずに、従来の Cmd+W と同じくアプリを隠す
                let _ = app_handle.hide();
            } else {
                let _ = app_handle.emit("menu_action", action);
            }
        }
        "new_tab" | "next_tab" | "prev_tab" => {
            // JSON クライアントの操作中に、背後のメインウィンドウのタブが変わらないようにする
            if focused_sub_window(app_handle).is_none() {
                let _ = app_handle.emit("menu_action", action);
            }
        }
        _ => {}
    }
}

// ウィンドウは非表示で作り、フロントが描画後に表示する。
// フロントの読み込みに失敗しても出てこないままにならないよう、一定時間後に表示する
fn show_window_after_timeout(window: tauri::WebviewWindow) {
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(3));
        if !window.is_visible().unwrap_or(true) {
            let _ = window.show();
        }
    });
}

// 設定ファイルを読み込む
fn load_config() -> Config {
    let config_path = dirs::home_dir()
        .map(|home| home.join(".config").join("cli-agent-chat").join("config.yaml"));

    if let Some(path) = config_path {
        if path.exists() {
            if let Ok(config_content) = std::fs::read_to_string(&path) {
                if let Ok(config) = serde_yaml::from_str::<Config>(&config_content) {
                    return config;
                }
            }
        }
    }

    Config::default()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            // 既存のインスタンスがある場合、そのウィンドウを前面に表示
            let _ = app
                .get_webview_window("main")
                .expect("no main window")
                .set_focus();
        }))
        .plugin(tauri_plugin_opener::init())
        .manage(AppState::default())
        .manage(claude_json::ClaudeState::default())
        .on_menu_event(handle_menu_event)
        .setup(|app| {
            let menu = build_menu(app)?;
            app.set_menu(menu)?;

            // メインウインドウのクローズイベントをハンドル
            let app_handle = app.handle().clone();

            if let Some(window) = app.get_webview_window("main") {
                show_window_after_timeout(window.clone());

                window.on_window_event(move |event| {
                    if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                        // クローズをキャンセル
                        api.prevent_close();

                        // アプリケーションを隠す
                        let _ = app_handle.hide();

                        println!("App hidden via close button");
                    }
                });
            }

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            start_shell,
            close_shell,
            reset_shells,
            claude_json::claude_reset,
            claude_json::claude_start,
            claude_json::claude_write,
            claude_json::claude_stop,
            terminal_input,
            terminal_resize,
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|app_handle, event| {
            match event {
                tauri::RunEvent::WindowEvent { label: _, event: _, .. } => {
                    // ウィンドウイベント処理
                }
                #[cfg(target_os = "macos")]
                tauri::RunEvent::Reopen { has_visible_windows: _, .. } => {
                    // macOS の dock アイコンクリック時の処理
                    if let Some(webview_window) = app_handle.get_webview_window("main") {
                        let _ = webview_window.unminimize();
                        let _ = webview_window.show();
                        let _ = webview_window.set_focus();
                    }
                }
                tauri::RunEvent::Exit => {
                    claude_json::stop_all_and_wait(app_handle);
                }
                _ => {}
            }
        });
}
