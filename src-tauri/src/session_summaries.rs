// チャットタブに付いたタブ名と要約 (tab_summary.rs) を、セッション ID ごとに覚えておく。
// 続きから始めるセッションの一覧 (SessionPicker) で、記録の題の代わりに出すため。
// 中身は会話の要約なので、tabs.json と同じく自分だけが読めるファイルにする
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const FILE_NAME: &str = "session-summaries.json";
const VERSION: u32 = 1;
// 古いものから捨てる。一覧に出るのは新しい 200 件 (Claude) / 100 件 (Codex) なので、接続先とディレクトリが
// いくつあっても足りる程度にする
const MAX_ENTRIES: usize = 1000;
const MAX_ID_CHARS: usize = 128;
// tab_summary.rs が揃えた後の長さより十分に長い。ここでは壊れた値でファイルが膨らまないようにするだけ
const MAX_TITLE_CHARS: usize = 200;
const MAX_SUMMARY_CHARS: usize = 2000;

// 読み直してから書くまでを、同じプロセスの中で直列にする (別のタブの保存と重なって片方を落とさない)
static LOCK: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub title: String,
    pub summary: String,
    // UNIX 時刻 (秒)
    pub updated_at: u64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Stored {
    version: u32,
    #[serde(default)]
    sessions: BTreeMap<String, Entry>,
}

fn file_path() -> Option<PathBuf> {
    crate::config_path().map(|path| path.with_file_name(FILE_NAME))
}

// ファイルが無ければ None
fn read(path: &Path) -> Result<Option<String>, String> {
    match std::fs::read_to_string(path) {
        Ok(content) => Ok(Some(content)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("Failed to read {}: {}", path.display(), e)),
    }
}

fn parse(path: &Path, content: &str) -> Result<BTreeMap<String, Entry>, String> {
    let stored: Stored = serde_json::from_str(content).map_err(|e| format!("Failed to parse {}: {}", path.display(), e))?;
    Ok(stored.sessions)
}

fn load_from(path: &Path) -> Result<BTreeMap<String, Entry>, String> {
    read(path)?.map_or_else(|| Ok(BTreeMap::new()), |content| parse(path, &content))
}

// Claude Code と Codex のセッション ID は UUID。キーに使えない文字のものは覚えない
fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.chars().count() <= MAX_ID_CHARS && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn truncate(text: &str, max: usize) -> String {
    text.trim().chars().take(max).collect()
}

// replace_title は、空の名前でも前の名前を残さずにそのまま書く (利用者がタブに付けた名前を外した時。
// CYBERNEURA-DEV-1512)。名前も要約も空になったら記録ごと消す
fn save_entry(path: &Path, id: &str, title: &str, summary: &str, now: u64, replace_title: bool) -> Result<(), String> {
    if !valid_id(id) {
        return Err(format!("Invalid session ID: {:?}", id));
    }
    let title = truncate(title, MAX_TITLE_CHARS);
    let summary = truncate(summary, MAX_SUMMARY_CHARS);
    if title.is_empty() && summary.is_empty() && !replace_title {
        return Ok(());
    }
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    // JSON として読めないファイルは作り直す (一覧の表示のためのキャッシュで、無くなっても記録の題に戻るだけ)。
    // 読み込み自体の失敗 (権限など) では書かない。空から書くと、読めていれば残った要約が全部消える
    let mut sessions = match read(path)? {
        None => BTreeMap::new(),
        Some(content) => parse(path, &content).unwrap_or_else(|e| {
            eprintln!("session summaries: {}", e);
            BTreeMap::new()
        }),
    };
    // 名前が空なら前の名前を残す (tab_summary.rs は空の名前をエラーにするが、このコマンドは空も受け付けるので消さない)
    let title = if title.is_empty() && !replace_title { sessions.get(id).map(|entry| entry.title.clone()).unwrap_or_default() } else { title };
    if title.is_empty() && summary.is_empty() {
        if sessions.remove(id).is_none() {
            return Ok(());
        }
    } else {
        sessions.insert(id.to_string(), Entry { title, summary, updated_at: now });
    }
    if sessions.len() > MAX_ENTRIES {
        let mut by_age: Vec<(u64, String)> = sessions.iter().map(|(key, entry)| (entry.updated_at, key.clone())).collect();
        by_age.sort();
        for (_, key) in by_age.into_iter().take(sessions.len() - MAX_ENTRIES) {
            sessions.remove(&key);
        }
    }
    let content = serde_json::to_string(&Stored { version: VERSION, sessions }).map_err(|e| e.to_string())?;
    crate::tab_state::save_to(path, &content)
}

fn now_seconds() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

#[tauri::command]
pub async fn session_summaries_load() -> Result<BTreeMap<String, Entry>, String> {
    let Some(path) = file_path() else {
        return Ok(BTreeMap::new());
    };
    tauri::async_runtime::spawn_blocking(move || load_from(&path)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn session_summary_save(session_id: String, title: String, summary: String, replace_title: Option<bool>) -> Result<(), String> {
    let Some(path) = file_path() else {
        return Err("The home directory is unknown".to_string());
    };
    tauri::async_runtime::spawn_blocking(move || save_entry(&path, &session_id, &title, &summary, now_seconds(), replace_title.unwrap_or(false)))
        .await
        .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::{load_from, save_entry, Entry, MAX_ENTRIES};

    fn temporary_directory(name: &str) -> std::path::PathBuf {
        let directory = std::env::temp_dir().join(format!("beckwell-session-summaries-{}-{}", name, std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        directory
    }

    const ID: &str = "c3d95954-5f63-4e8b-80c3-0565271bd41e";

    #[test]
    fn load_returns_an_empty_map_when_the_file_does_not_exist() {
        // Arrange
        let directory = temporary_directory("missing");

        // Act
        let loaded = load_from(&directory.join("session-summaries.json"));

        // Assert
        assert_eq!(loaded, Ok(Default::default()));
    }

    #[test]
    fn save_replaces_the_entry_of_the_session_and_keeps_the_others() {
        // Arrange
        let directory = temporary_directory("roundtrip");
        let path = directory.join("session-summaries.json");
        save_entry(&path, ID, "最初の名前", "first", 100, false).unwrap();
        save_entry(&path, "other", "別のセッション", "other summary", 110, false).unwrap();

        // Act
        save_entry(&path, ID, "  ケーブル購入報告 ", " Amazon で USB ケーブルを買った ", 200, false).unwrap();
        let loaded = load_from(&path).unwrap();

        // Assert
        assert_eq!(
            loaded.get(ID),
            Some(&Entry { title: "ケーブル購入報告".into(), summary: "Amazon で USB ケーブルを買った".into(), updated_at: 200 })
        );
        assert_eq!(loaded.get("other").map(|entry| entry.title.as_str()), Some("別のセッション"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn save_keeps_the_previous_title_when_only_a_summary_is_given() {
        // Arrange
        let directory = temporary_directory("title");
        let path = directory.join("session-summaries.json");
        save_entry(&path, ID, "ケーブル購入報告", "old", 100, false).unwrap();

        // Act
        save_entry(&path, ID, "", "new", 200, false).unwrap();

        // Assert
        let entry = load_from(&path).unwrap().remove(ID).unwrap();
        assert_eq!((entry.title.as_str(), entry.summary.as_str()), ("ケーブル購入報告", "new"));
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn save_can_clear_the_title_when_asked() {
        // Arrange
        let directory = temporary_directory("clear");
        let path = directory.join("session-summaries.json");
        save_entry(&path, ID, "利用者の名前", "summary", 100, false).unwrap();
        save_entry(&path, "other", "名前だけ", "", 100, false).unwrap();

        // Act
        save_entry(&path, ID, "", "summary", 200, true).unwrap();
        save_entry(&path, "other", "", "", 200, true).unwrap();

        // Assert
        let mut sessions = load_from(&path).unwrap();
        let entry = sessions.remove(ID).unwrap();
        assert_eq!((entry.title.as_str(), entry.summary.as_str()), ("", "summary"));
        // 名前も要約も無くなった記録は消す
        assert!(!sessions.contains_key("other"));
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn save_rejects_an_id_that_is_not_a_session_id() {
        // Arrange
        let directory = temporary_directory("invalid");
        let path = directory.join("session-summaries.json");

        // Act
        let results = ["", "../x", "a b", &"a".repeat(129)].map(|id| save_entry(&path, id, "t", "s", 1, false));

        // Assert
        assert!(results.iter().all(|result| result.is_err()), "{:?}", results);
        assert!(!path.exists());
    }

    #[test]
    fn save_drops_the_oldest_entries_beyond_the_limit() {
        // Arrange
        let directory = temporary_directory("limit");
        let path = directory.join("session-summaries.json");
        let sessions: std::collections::BTreeMap<String, Entry> = (0..MAX_ENTRIES as u64)
            .map(|i| (format!("id-{}", i), Entry { title: String::new(), summary: "s".into(), updated_at: 1000 + i }))
            .collect();
        let content = serde_json::json!({ "version": 1, "sessions": sessions }).to_string();
        crate::tab_state::save_to(&path, &content).unwrap();

        // Act
        save_entry(&path, "newest", "t", "s", 5000, false).unwrap();
        let loaded = load_from(&path).unwrap();

        // Assert
        assert_eq!(loaded.len(), MAX_ENTRIES);
        assert!(!loaded.contains_key("id-0"), "the oldest is dropped");
        assert!(loaded.contains_key("id-1"));
        assert!(loaded.contains_key("newest"));
        let _ = std::fs::remove_dir_all(&directory);
    }

    // 読めないファイルでも、ディレクトリに書ければ rename で置き換えられてしまう (読めないまま空から書くと全件が消える)
    #[cfg(unix)]
    #[test]
    fn save_keeps_the_file_when_it_cannot_be_read() {
        // Arrange
        use std::os::unix::fs::PermissionsExt;
        let directory = temporary_directory("unreadable");
        let path = directory.join("session-summaries.json");
        save_entry(&path, "other", "残す", "s", 1, false).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).unwrap();
        if std::fs::read_to_string(&path).is_ok() {
            // root で動かすと権限を無視して読めるので、この条件を作れない
            let _ = std::fs::remove_dir_all(&directory);
            return;
        }

        // Act
        let result = save_entry(&path, ID, "t", "s", 2, false);

        // Assert
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert!(result.is_err(), "{:?}", result);
        let loaded = load_from(&path).unwrap();
        assert!(loaded.contains_key("other") && !loaded.contains_key(ID), "{:?}", loaded);
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn save_starts_over_when_the_file_is_not_readable_json() {
        // Arrange
        let directory = temporary_directory("broken");
        let path = directory.join("session-summaries.json");
        crate::tab_state::save_to(&path, "{ not json").unwrap();

        // Act
        save_entry(&path, ID, "t", "s", 1, false).unwrap();

        // Assert
        assert_eq!(load_from(&path).unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(&directory);
    }
}
