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
mod persistent_session;
#[cfg(target_os = "macos")]
mod quit;
mod session_summaries;
mod settings;
mod tab_state;
mod tab_summary;
mod target;

// タブ 1 つぶんの PTY
// master を個別の Mutex にしているのは、resize の間セッション一覧のロックを握らないため。
// 入力はチャネル経由で専用スレッドが書く (受付順を保証し、子プロセスが入力を読まずに
// 書き込みがブロックしても tokio のワーカーを塞がないため)
struct PtySession {
    master: Arc<Mutex<Box<dyn MasterPty + Send>>>,
    input_tx: SyncSender<Vec<u8>>,
    child: Box<dyn Child + Send + Sync>,
    // ローカルのシェルか (リモートの子プロセスは手元の ssh / kubectl で、その cwd には意味が無い)
    local: bool,
}

// 全セッションの状態。1 つの Mutex にまとめているのは、reset_shells の「一覧を空にして世代を進める」と
// start_shell の「世代が変わっていなければ登録する」を原子的にするため
#[derive(Default)]
struct Sessions {
    map: HashMap<u32, PtySession>,
    // reset_shells のたびに進む。フロントのページが入れ替わった後に完了した start_shell を拒否するのに使う
    generation: u64,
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
    code: Option<u32>,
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
    // チャットタブで claude を起動するディレクトリ
    #[serde(rename = "workingDirectory")]
    working_directory: Option<String>,
    // ローカル以外の接続先 (SSH / Kubernetes)
    #[serde(default)]
    targets: Vec<target::TargetConfig>,
    // 起動時に開くタブ。無ければローカルの Claude のチャット
    #[serde(rename = "startupTab")]
    startup_tab: Option<StartupTab>,
    // タブ名と要約の自動生成 (tab_summary.rs)。既定は無効
    #[serde(rename = "tabSummary", default)]
    tab_summary: tab_summary::TabSummaryConfig,
    // 終了した時のタブを次の起動で開き直す (tab_state.rs)。省略時は有効
    #[serde(rename = "restoreTabs")]
    restore_tabs: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StartupTab {
    #[serde(default = "default_target_name")]
    target: String,
    mode: TabMode,
    agent: target::Agent,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum TabMode {
    Chat,
    Terminal,
}

fn default_target_name() -> String {
    target::LOCAL_TARGET.to_string()
}

#[derive(Clone, Serialize)]
struct TargetInfo {
    name: String,
    kind: &'static str,
    // その接続先で使えるエージェント
    agents: Vec<target::Agent>,
    // 権限確認を飛ばして起動する接続先 (新規タブの画面が Yolo の印を出す)
    #[serde(rename = "skipPermissions")]
    skip_permissions: bool,
}

#[derive(Clone, Serialize)]
struct TargetList {
    targets: Vec<TargetInfo>,
    // 設定ファイルを読めなかった理由。この時 targets はローカルだけになる
    error: Option<String>,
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
    let mut cmd = target::pty_command(&target, agent);
    if explicit_cwd && target.is_local() {
        if let Some(directory) = &target.working_directory {
            cmd.cwd(directory);
            cmd.env(target::CWD_ENV, directory);
        }
    }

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

    // ローカルでは、選んだエージェントのコマンドか startupCommand を最初の入力として送る
    // rc が cd していても、コマンドを実行する前に指定した cwd に戻す (ディレクトリは環境変数で渡してある)。
    let restore_cwd = explicit_cwd && target.is_local() && target.working_directory.is_some();
    // plain (サブターミナル) は、startupCommand を実行しない素のシェル
    let startup_command = if plain { None } else { config.startup_command.as_deref() };
    if let Some(input) = target::pty_initial_input(&target, agent, startup_command, restore_cwd) {
        // ConPTY の先の PowerShell は、Enter として CR を待つ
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

fn remove_session(app_handle: &AppHandle, id: u32) -> Option<PtySession> {
    let state = app_handle.state::<AppState>();
    let mut sessions = state.sessions.lock().unwrap();
    sessions.map.remove(&id)
}

// シェルが終了した時の後始末
fn on_shell_exited(app_handle: &AppHandle, id: u32) {
    // close_shell で取り除き済みなら、フロントは既にタブを閉じている
    let Some(mut session) = remove_session(app_handle, id) else {
        return;
    };

    // 終了コードはフロントが使う (リモートの接続に失敗した時は、タブを残して理由を読めるようにする)
    let code = session.child.wait().ok().map(|status| status.exit_code());
    let _ = app_handle.emit("terminal_exit", TerminalExit { id, code });
}

// portable-pty の kill は SIGHUP 後に終了を待つので、呼び出し元を待たせないよう別スレッドで行う
fn terminate_session(mut session: PtySession) {
    std::thread::spawn(move || {
        let _ = session.child.kill();
        let _ = session.child.wait();
    });
}

// タブを閉じる (シェルを終了させる)
#[tauri::command]
async fn close_shell(id: u32, app_handle: AppHandle) -> Result<(), String> {
    if let Some(session) = remove_session(&app_handle, id) {
        terminate_session(session);
    }
    Ok(())
}

// ローカルのシェルの今の作業ディレクトリ (シェルの中で cd した先)。リモートや、読めない時は None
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

// macOS には /proc が無いので proc_pidinfo で読む (lsof は、GUI から起動したアプリには LANG が無く、
// ASCII 以外の文字を \xNN にエスケープして出す)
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

// Windows では、ほかのプロセスの作業ディレクトリを読む公開の API が無い
#[cfg(windows)]
fn process_cwd(_pid: u32) -> Option<String> {
    None
}

// アプリを隠す (ウィンドウの閉じるボタンと、タブが 1 つも無い時の Cmd+W)。タブのプロセスは動かしたままにする。
// macOS 以外にはアプリを隠す操作が無い。ウィンドウを隠すと Dock に当たる戻り口も無くなるので、最小化してタスクバーに残す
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

// タブが 1 つも無い時の Cmd+W で呼ばれる
#[tauri::command]
async fn hide_app(app_handle: AppHandle) -> Result<(), String> {
    hide_application(&app_handle)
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
    // macOS 以外では Ctrl+T / Ctrl+W をターミナルのシェル (readline) が使うので、Shift を足したキーにする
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
    let next_tab = MenuItemBuilder::with_id("next_tab", "Show Next Tab")
        .accelerator("CmdOrCtrl+Shift+]")
        .build(app)?;
    let prev_tab = MenuItemBuilder::with_id("prev_tab", "Show Previous Tab")
        .accelerator("CmdOrCtrl+Shift+[")
        .build(app)?;

    // 設定のフォーム (CYBERNEURA-DEV-1302)。Cmd+, は macOS の Settings の定番
    let open_settings = MenuItemBuilder::with_id("open_settings", "Settings…")
        .accelerator("CmdOrCtrl+,")
        .build(app)?;

    let open_about = MenuItemBuilder::with_id("open_about", "About Beckwell").build(app)?;
    // The licenses of the bundled third-party code (THIRD-PARTY-NOTICES.txt), shown in the page's
    // LicensesModal.svelte. The app menu is built on Windows too, so it is reachable there as well
    let open_licenses = MenuItemBuilder::with_id("open_licenses", "Third-Party Licenses").build(app)?;

    let app_menu = SubmenuBuilder::new(app, "Beckwell")
        // macOS 標準の About パネルは「Version X (Y)」の 1 行しか出せず、ビルド日時の 2 行目を置けないので、
        // フロントの About 画面 (AboutModal.svelte) を開く (CYBERNEURA-DEV-1460)
        .item(&open_about)
        .item(&open_licenses)
        .separator()
        .item(&open_settings)
        .separator();
    // CLI の symlink・Services・アプリを隠す項目は macOS のもの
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

// タブの操作は全てフロントが行う (タブの一覧を持っているのはフロントなので)
fn handle_menu_event(app_handle: &AppHandle, event: tauri::menu::MenuEvent) {
    let action = event.id().as_ref();
    #[cfg(target_os = "macos")]
    if action == quit::MENU_ID {
        app_handle.exit(0);
        return;
    }
    if action == "install_cli" {
        install_cli(app_handle.clone());
        return;
    }
    if action == "open_about" || action == "open_licenses" {
        // About はメインウインドウの中に出すので、最小化・隠した状態でも見えるように先に出す
        // (アプリのメニューはその状態でも選べる)
        // Third-Party Licenses is shown in the window too, so it does the same
        #[cfg(target_os = "macos")]
        let _ = app_handle.show();
        if let Some(window) = app_handle.get_webview_window("main") {
            let _ = window.unminimize();
            let _ = window.show();
            let _ = window.set_focus();
        }
    }
    if matches!(
        action,
        "new_tab"
            | "new_terminal_tab"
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

// パスワードの入力を待つことがあるので、メニューのイベントを処理するスレッドを塞がない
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

// 設定ファイルの場所。環境変数 BECKWELL_CONFIG があればそのパス (普段の設定を書き換えずに試すため)。
// ホームディレクトリが分からなければ None
pub(crate) fn config_path() -> Option<std::path::PathBuf> {
    std::env::var_os("BECKWELL_CONFIG")
        .map(std::path::PathBuf::from)
        .or_else(|| dirs::home_dir().map(|home| home.join(".config").join("beckwell").join("config.yaml")))
}

// 設定ファイルを読み込む。ファイルが無い・空の時は既定値。
// `config_override_command` があれば、その出力の YAML をマージする (config_override.rs。結果は
// キャッシュされ、1Password の認証は最初の 1 回だけ)。取得に失敗した時と、マージした結果が
// 設定として読めない時は、ローカルの config.yaml だけで動く (取得先の 1 つの値のせいで全部の
// 設定を失わないように。理由は Settings 画面に出る)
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
    // 適用済み (取得 YAML 側にあっても再帰取得はしない)
    doc.remove(config_override::CONFIG_OVERRIDE_COMMAND_KEY);
    target::drop_removed_agents(&mut doc);
    serde_yaml::from_value::<Config>(serde_yaml::Value::Mapping(doc))
        .map_err(|e| format!("Failed to parse {}: {}", path.display(), e))
}

/// Settings 画面の保存の前に、変更後のローカルの設定全体を確かめる。
fn validate_config_doc(doc: &serde_yaml::Mapping) -> Result<(), String> {
    let mut doc = doc.clone();
    doc.remove(config_override::CONFIG_OVERRIDE_COMMAND_KEY);
    target::drop_removed_agents(&mut doc);
    let config = serde_yaml::from_value::<Config>(serde_yaml::Value::Mapping(doc))
        .map_err(|e| format!("The settings are not valid: {e}"))?;
    target::build_targets(&config.targets).map(|_| ())
}

/// Settings 画面 (CYBERNEURA-DEV-1302) に出す内容。秘密は含めない。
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
    /// config_override_command が値を与えるキー (フォームでは読み取り専用)
    overridden: Vec<String>,
    override_error: Option<String>,
    /// config_override_command をまだ読み込んでいない (読み込み中) ので、override されうる項目をロック中
    override_pending: bool,
}

/// override の状態。`wait` が false ならコマンドを実行も待機もせず、キャッシュだけを見る
/// (コマンドが認証待ちで止まっていても Settings を開けて、壊れたコマンドを走らせずに直せるように)。
/// 結果が無ければ、ローカルにコマンドがある時はコマンド以外をロックする。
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
            // load_config と同じく、マージした結果が設定として読めなければ override は使われない
            // (ローカルだけで動いている)。そのことを画面に出し、どのキーが効くか分からないのでロックする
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

// Settings 画面の表示内容。`load_override` が true の時だけ config_override_command を実行して待つ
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

// Settings 画面の変更をローカルの config.yaml へ保存する。override 由来のキーは拒否する。
// override の判定から保存までを 1 つの保存として直列化する (片方が config_override_command を
// 変えた直後に、もう片方が古い判定のまま override 由来のキーを書けないように)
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
        // コマンドを実行も待機もしない (壊れたコマンドを直す保存で、そのコマンドを走らせない)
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

// config_override_command を試しに実行し、上書きする値の件数だけを返す (値は返さない)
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

// 設定ファイルを既定のアプリで開く / Finder で表示する。無ければ空のファイルを 600 で作る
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

// 接続先の名前 (省略時はローカル) から、接続先と設定を引く。
// 設定ファイルを読めない時も、ローカルは既定値で使えるようにする
fn resolve_target(name: Option<&str>) -> Result<(target::Target, Config), String> {
    let name = name.unwrap_or(target::LOCAL_TARGET);
    if name == target::LOCAL_TARGET {
        let config = load_config().unwrap_or_default();
        return Ok((target::Target::local(config.working_directory.clone()), config));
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
    // 起動時に開くタブ。設定が無い・読めない時は None (フロントが既定のタブを開く)
    tab: Option<StartupTab>,
    // 終了した時のタブを開き直すか
    restore_tabs: bool,
}

// 起動時にフロントが読む設定。設定を読めない時は既定値
#[tauri::command]
async fn get_startup_settings() -> StartupSettings {
    let config = load_config().unwrap_or_default();
    StartupSettings { tab: config.startup_tab, restore_tabs: config.restore_tabs.unwrap_or(true) }
}

// タブ名と要約の自動生成の設定のうち、フロントが使うもの (有効か・要約の出し方・間隔)。
// 設定を読めない時は無効として扱う (新規タブの画面がその理由を出している)
#[tauri::command]
async fn get_tab_summary_config() -> tab_summary::FrontendTabSummary {
    (&load_config().unwrap_or_default().tab_summary).into()
}

// タブ名と要約を作る。content はフロントが切り出したタブの最近の中身、other_titles は他のタブの今の名前。
// 設定は毎回読み直す (provider を書き換えたら、アプリを起動し直さずに次の生成から効く)
#[tauri::command]
async fn tab_summary_generate(content: String, other_titles: Vec<String>) -> Result<tab_summary::TabSummary, String> {
    let config = load_config()?;
    tab_summary::generate(&config.tab_summary, &content, &other_titles).await
}

// 新規タブの画面に出す接続先の一覧。ローカルは常に先頭にある
#[tauri::command]
async fn get_targets() -> TargetList {
    let local = target::Target::local(None);
    let local = TargetInfo {
        name: local.name,
        kind: "local",
        agents: local.agents,
        skip_permissions: local.skip_permissions,
    };
    match load_config().and_then(|config| target::build_targets(&config.targets)) {
        Ok(targets) => TargetList {
            targets: std::iter::once(local)
                .chain(targets.iter().map(|t| TargetInfo {
                    name: t.name.clone(),
                    kind: t.kind(),
                    agents: t.agents.clone(),
                    skip_permissions: t.skip_permissions,
                }))
                .collect(),
            error: None,
        },
        Err(error) => TargetList {
            targets: vec![local],
            error: Some(error),
        },
    }
}

// 接続先のアバターを img の src に入れる文字列で返す。設定が無ければ None。
// フロントは接続先の名前だけを渡し、読むファイルは config.yaml に書かれたものに限る (avatar.rs)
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
    // 起動済みのインスタンスがあれば、この引数は single-instance がそちらへ渡し、ここで使われずに終わる
    let initial_request = cli::request_from_args(std::env::args().skip(1).collect(), None);

    // single-instance は最初に登録する (2 つ目のプロセスが、ほかのプラグインを初期化する前に終わるように)
    let builder = tauri::Builder::default().plugin(tauri_plugin_single_instance::init(|app, args, cwd| {
        cli::handle_second_instance(app, args, &cwd);
    }));
    // macOS は notify.rs が OS の API を直接呼ぶ
    #[cfg(not(target_os = "macos"))]
    let builder = builder.plugin(tauri_plugin_notification::init());
    builder
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .manage(AppState::default())
        .manage(cli::CliState::default())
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

            // メインウインドウのクローズイベントをハンドル
            let app_handle = app.handle().clone();

            if let Some(window) = app.get_webview_window("main") {
                show_window_after_timeout(window.clone());

                window.on_window_event(move |event| {
                    if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                        // クローズをキャンセル
                        api.prevent_close();

                        let _ = hide_application(&app_handle);

                        println!("App hidden via close button");
                    }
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
            attachments::save_attachment,
            attachments::import_attachment,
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
                    agent_process::stop_all_and_wait(app_handle);
                }
                _ => {}
            }
        });
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use super::process_cwd;

    #[cfg(unix)]
    #[test]
    fn process_cwd_reads_the_working_directory_of_a_running_process() {
        // Arrange: ASCII 以外の文字を含むディレクトリ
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
}
