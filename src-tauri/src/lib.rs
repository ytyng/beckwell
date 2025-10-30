use portable_pty::{CommandBuilder, MasterPty, PtySize};
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager};

// PTY の状態を保持する構造体
struct PtyState {
    master: Arc<Mutex<Box<dyn MasterPty + Send>>>,
    writer: Arc<Mutex<Box<dyn Write + Send>>>,
    _child: Box<dyn portable_pty::Child + Send>,
}

// グローバルステートの管理
struct AppState {
    pty: Arc<Mutex<Option<PtyState>>>,
}

// 設定ファイルの構造体
#[derive(Debug, Serialize, Deserialize, Default)]
struct Config {
    #[serde(rename = "startupCommand")]
    startup_command: Option<String>,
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
#[tauri::command]
async fn start_shell(app_handle: AppHandle) -> Result<(), String> {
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

    let master = Arc::new(Mutex::new(pty_pair.master));
    let writer = Arc::new(Mutex::new(writer));

    // PTY の状態を保存
    let pty_state = PtyState {
        master: Arc::clone(&master),
        writer: Arc::clone(&writer),
        _child: child,
    };

    *state.pty.lock().unwrap() = Some(pty_state);

    // startupCommand があれば実行
    if let Some(startup_command) = config.startup_command {
        let mut writer_for_startup = writer.lock().unwrap();
        let command_with_newline = format!("{}\n", startup_command);
        let _ = writer_for_startup.write_all(command_with_newline.as_bytes());
        let _ = writer_for_startup.flush();
    }

    // 出力を読み取るスレッドを起動
    let app_handle_clone = app_handle.clone();
    tokio::spawn(async move {
        let mut reader = reader;
        let mut incomplete_utf8 = Vec::new();

        loop {
            let mut buf = [0u8; 8192];
            let n = match reader.read(&mut buf) {
                Ok(n) => n,
                Err(e) => {
                    eprintln!("Failed to read from PTY: {}", e);
                    break;
                }
            };

            if n == 0 {
                // シェルプロセスが終了した場合、アプリを正規手順で終了
                app_handle_clone.exit(0);
                break;
            }

            // 前回の未完了バイト列と結合
            let mut combined = incomplete_utf8.clone();
            combined.extend_from_slice(&buf[..n]);

            // UTF-8として有効な部分を見つける
            let valid_end = find_valid_utf8_end(&combined);

            // 有効な部分だけを文字列に変換
            if valid_end > 0 {
                let output = String::from_utf8_lossy(&combined[..valid_end]).to_string();
                let _ = app_handle_clone.emit("terminal_output", output);
            }

            // 残りを次回まで保持
            incomplete_utf8 = combined[valid_end..].to_vec();

            tokio::time::sleep(tokio::time::Duration::from_millis(10)).await;
        }
    });

    Ok(())
}

// ターミナルの入力を PTY に送信
#[tauri::command]
async fn terminal_input(data: String, app_handle: AppHandle) -> Result<(), String> {
    let state = app_handle.state::<AppState>();
    let pty = state.pty.lock().unwrap();

    if let Some(pty_state) = &*pty {
        let mut writer = pty_state.writer.lock().unwrap();
        writer
            .write_all(data.as_bytes())
            .map_err(|e| format!("Failed to write to PTY: {}", e))?;
        writer
            .flush()
            .map_err(|e| format!("Failed to flush PTY: {}", e))?;
    }

    Ok(())
}

// ターミナルのリサイズ
#[tauri::command]
async fn terminal_resize(cols: u16, rows: u16, app_handle: AppHandle) -> Result<(), String> {
    let state = app_handle.state::<AppState>();
    let pty = state.pty.lock().unwrap();

    if let Some(pty_state) = &*pty {
        let master = pty_state.master.lock().unwrap();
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
        .manage(AppState {
            pty: Arc::new(Mutex::new(None)),
        })
        .setup(|app| {
            // メインウインドウのクローズイベントをハンドル
            let app_handle = app.handle().clone();

            if let Some(window) = app.get_webview_window("main") {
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
                _ => {}
            }
        });
}
