// Claude Code の sandbox の設定 (設定ファイルの sandbox.enabled) の読み書き。
// 手元のファイルを直接読むので、ローカルの接続先だけが対象
use std::path::{Path, PathBuf};

const LOCAL_SETTINGS: &str = ".claude/settings.local.json";
const PROJECT_SETTINGS: &str = ".claude/settings.json";

// ファイルが無い・JSON として読めない・キーが無い時は None
fn read_enabled(path: &Path) -> Option<bool> {
    let content = std::fs::read_to_string(path).ok()?;
    let json: serde_json::Value = serde_json::from_str(&content).ok()?;
    json.get("sandbox")?.get("enabled")?.as_bool()
}

// 作業ディレクトリから上へ探す階層の数。リポジトリのサブディレクトリで起動した時に、ルートの設定を見つけるため
const MAX_DEPTH: usize = 4;

// 作業ディレクトリと、その上のディレクトリ (近い順)
fn ancestors(directory: &Path) -> impl Iterator<Item = &Path> {
    directory.ancestors().take(MAX_DEPTH + 1)
}

// 作業ディレクトリに近い順に、個人用の設定 → 共有の設定を探し、最後に利用者の設定を見る。最初に見つかった値を返す。
// どこにも無ければ無効 (Claude Code の既定)
fn status(directory: &Path, home: &Path) -> bool {
    ancestors(directory)
        .flat_map(|d| [d.join(LOCAL_SETTINGS), d.join(PROJECT_SETTINGS)])
        .chain([home.join(PROJECT_SETTINGS)])
        .find_map(|path| read_enabled(&path))
        .unwrap_or(false)
}

// 書き込む先の個人用の設定。今の値を決めている設定があるディレクトリのものにする
// (それより遠いファイルに書いても、近い側の設定が勝って無効にならない)。
// 値を決めているのが利用者の設定か、どこにも無い時は、近い既存のファイル。それも無ければ作業ディレクトリに作る
fn local_settings_path(directory: &Path) -> PathBuf {
    let has_value = |d: &&Path| {
        read_enabled(&d.join(LOCAL_SETTINGS)).is_some() || read_enabled(&d.join(PROJECT_SETTINGS)).is_some()
    };
    ancestors(directory)
        .find(has_value)
        .or_else(|| ancestors(directory).find(|d| d.join(LOCAL_SETTINGS).is_file()))
        .unwrap_or(directory)
        .join(LOCAL_SETTINGS)
}

// 個人用の設定に sandbox.enabled = false を書く。他のキーは残す
fn disable(directory: &Path) -> Result<PathBuf, String> {
    let path = local_settings_path(directory);
    let mut json = match std::fs::read_to_string(&path) {
        Ok(content) => serde_json::from_str(&content)
            .map_err(|e| format!("Failed to parse {}: {}", path.display(), e))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => serde_json::json!({}),
        Err(e) => return Err(format!("Failed to read {}: {}", path.display(), e)),
    };
    let sandbox = json
        .as_object_mut()
        .ok_or_else(|| format!("{} is not a JSON object", path.display()))?
        .entry("sandbox")
        .or_insert_with(|| serde_json::json!({}))
        .as_object_mut()
        .ok_or_else(|| format!("sandbox is not an object in {}", path.display()))?;
    sandbox.insert("enabled".to_string(), serde_json::Value::Bool(false));

    let output = serde_json::to_string_pretty(&json).map_err(|e| e.to_string())?;
    if let Some(directory) = path.parent() {
        std::fs::create_dir_all(directory)
            .map_err(|e| format!("Failed to create {}: {}", directory.display(), e))?;
    }
    // 書いている途中のファイルを Claude Code に読ませないよう、別名で書いてから置き換える
    let temporary = path.with_extension(format!("json.tmp-{}", std::process::id()));
    std::fs::write(&temporary, output + "\n")
        .and_then(|_| std::fs::rename(&temporary, &path))
        .map_err(|e| {
            let _ = std::fs::remove_file(&temporary);
            format!("Failed to write {}: {}", path.display(), e)
        })?;
    Ok(path)
}

// 接続先がローカルの時の、作業ディレクトリ。cwd の解釈は agent_start と同じ
fn local_project_directory(target: Option<String>, cwd: Option<String>) -> Result<Option<PathBuf>, String> {
    let (target, _config) = super::resolve_target(target.as_deref())?;
    if !target.is_local() {
        return Ok(None);
    }
    Ok(crate::agent_process::resolve_cwd(&target, cwd)?.map(PathBuf::from))
}

// sandbox が有効か。リモートの接続先 (設定ファイルを手元からは読めない) では None
#[tauri::command]
pub async fn claude_sandbox_status(target: Option<String>, cwd: Option<String>) -> Result<Option<bool>, String> {
    let Some(project_directory) = local_project_directory(target, cwd)? else {
        return Ok(None);
    };
    let home = dirs::home_dir().ok_or("Could not determine the home directory")?;
    Ok(Some(status(&project_directory, &home)))
}

// その作業ディレクトリの sandbox を無効にする。起動済みの claude には、起動し直すまで反映されないことがある
#[tauri::command]
pub async fn claude_sandbox_disable(target: Option<String>, cwd: Option<String>) -> Result<(), String> {
    let project_directory = local_project_directory(target, cwd)?
        .ok_or("The sandbox setting can only be changed on the local target")?;
    disable(&project_directory).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> (PathBuf, PathBuf) {
        let root = std::env::temp_dir().join(format!("cli-agent-chat-sandbox-{}-{}", name, std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let project = root.join("project");
        let home = root.join("home");
        std::fs::create_dir_all(project.join(".claude")).unwrap();
        std::fs::create_dir_all(home.join(".claude")).unwrap();
        (project, home)
    }

    fn write_enabled(path: PathBuf, enabled: bool) {
        std::fs::write(path, format!("{{\"sandbox\":{{\"enabled\":{}}}}}", enabled)).unwrap();
    }

    #[test]
    fn status_prefers_local_then_project_then_user_settings() {
        // Arrange
        let (project, home) = fixture("precedence");

        // Act & Assert
        assert!(!status(&project, &home));

        write_enabled(home.join(PROJECT_SETTINGS), true);
        assert!(status(&project, &home));

        write_enabled(project.join(PROJECT_SETTINGS), false);
        assert!(!status(&project, &home));

        write_enabled(project.join(LOCAL_SETTINGS), true);
        assert!(status(&project, &home));
    }

    #[test]
    fn subdirectory_uses_the_settings_of_the_nearest_ancestor() {
        // Arrange
        let (project, home) = fixture("ancestor");
        let subdirectory = project.join("a/b");
        std::fs::create_dir_all(&subdirectory).unwrap();
        write_enabled(project.join(LOCAL_SETTINGS), true);

        // Act
        let before = status(&subdirectory, &home);
        let path = disable(&subdirectory).unwrap();

        // Assert
        assert!(before);
        assert_eq!(path, project.join(LOCAL_SETTINGS));
        assert!(!status(&subdirectory, &home));
        assert!(!subdirectory.join(".claude").exists());
    }

    #[test]
    fn disable_overrides_a_nearer_shared_setting_than_an_existing_local_file() {
        // Arrange
        let (project, home) = fixture("nearer");
        let subdirectory = project.join("a");
        std::fs::create_dir_all(subdirectory.join(".claude")).unwrap();
        std::fs::write(project.join(LOCAL_SETTINGS), "{\"permissions\":{}}").unwrap();
        write_enabled(subdirectory.join(PROJECT_SETTINGS), true);

        // Act
        let path = disable(&subdirectory).unwrap();

        // Assert
        assert_eq!(path, subdirectory.join(LOCAL_SETTINGS));
        assert!(!status(&subdirectory, &home));
        assert_eq!(std::fs::read_to_string(project.join(LOCAL_SETTINGS)).unwrap(), "{\"permissions\":{}}");
    }

    #[test]
    fn status_skips_settings_without_the_key_or_with_broken_json() {
        // Arrange
        let (project, home) = fixture("skip");
        std::fs::write(project.join(LOCAL_SETTINGS), "{\"permissions\":{}}").unwrap();
        std::fs::write(project.join(PROJECT_SETTINGS), "{broken").unwrap();
        write_enabled(home.join(PROJECT_SETTINGS), true);

        // Act
        let result = status(&project, &home);

        // Assert
        assert!(result);
    }

    #[test]
    fn disable_keeps_other_settings() {
        // Arrange
        let (project, home) = fixture("disable");
        write_enabled(home.join(PROJECT_SETTINGS), true);
        std::fs::write(
            project.join(LOCAL_SETTINGS),
            "{\"permissions\":{\"allow\":[\"Bash(ls:*)\"]},\"sandbox\":{\"enabled\":true,\"allowUnsandboxedCommands\":false}}",
        )
        .unwrap();

        // Act
        let path = disable(&project).unwrap();

        // Assert
        let json: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "permissions": {"allow": ["Bash(ls:*)"]},
                "sandbox": {"enabled": false, "allowUnsandboxedCommands": false},
            })
        );
        assert!(!status(&project, &home));
    }

    #[test]
    fn disable_creates_the_settings_file_and_directory() {
        // Arrange
        let (project, home) = fixture("create");
        std::fs::remove_dir_all(project.join(".claude")).unwrap();
        write_enabled(home.join(PROJECT_SETTINGS), true);

        // Act
        disable(&project).unwrap();

        // Assert
        assert_eq!(read_enabled(&project.join(LOCAL_SETTINGS)), Some(false));
        assert!(!status(&project, &home));
    }

    #[test]
    fn disable_does_not_overwrite_settings_it_cannot_parse() {
        // Arrange
        let (project, _home) = fixture("broken");
        std::fs::write(project.join(LOCAL_SETTINGS), "{broken").unwrap();

        // Act
        let result = disable(&project);

        // Assert
        assert!(result.unwrap_err().starts_with("Failed to parse"));
        assert_eq!(std::fs::read_to_string(project.join(LOCAL_SETTINGS)).unwrap(), "{broken");
        assert_eq!(std::fs::read_dir(project.join(".claude")).unwrap().count(), 1);
    }
}
