// Saving and loading the tab state (the open tabs and the front tab). The frontend uses it to
// reopen tabs after a restart.
// The content is JSON defined by the frontend (src/lib/tab-state.ts) and is not interpreted here
use std::path::{Path, PathBuf};

const FILE_NAME: &str = "tabs.json";

// Put it in the same directory as the config file (so trying things with BECKWELL_CONFIG replacing
// the config doesn't break the usual state)
fn state_path() -> Option<PathBuf> {
    crate::config_path().map(|path| path.with_file_name(FILE_NAME))
}

fn load_from(path: &Path) -> Result<Option<String>, String> {
    match std::fs::read_to_string(path) {
        Ok(content) => Ok(Some(content)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("Failed to read {}: {}", path.display(), e)),
    }
}

// Write to another name and then replace (so quitting in the middle of writing doesn't leave an
// unreadable file).
// It contains input drafts and working directories, so make it readable only by us
pub(crate) fn save_to(path: &Path, state: &str) -> Result<(), String> {
    use std::io::Write;
    let describe = |e: std::io::Error| format!("Failed to write {}: {}", path.display(), e);
    if let Some(directory) = path.parent() {
        std::fs::create_dir_all(directory).map_err(describe)?;
    }
    let temporary = path.with_extension("json.tmp");
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(&temporary).and_then(|mut file| file.write_all(state.as_bytes())).map_err(describe)?;
    std::fs::rename(&temporary, path).map_err(describe)
}

// The saved state. None if there is none
#[tauri::command]
pub async fn tab_state_load() -> Result<Option<String>, String> {
    let Some(path) = state_path() else {
        return Ok(None);
    };
    tauri::async_runtime::spawn_blocking(move || load_from(&path))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn tab_state_save(state: String) -> Result<(), String> {
    let Some(path) = state_path() else {
        return Err("The home directory is unknown".to_string());
    };
    tauri::async_runtime::spawn_blocking(move || save_to(&path, &state))
        .await
        .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::{load_from, save_to};

    fn temporary_directory(name: &str) -> std::path::PathBuf {
        let directory = std::env::temp_dir().join(format!("beckwell-tab-state-{}-{}", name, std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        directory
    }

    #[test]
    fn load_returns_none_when_the_file_does_not_exist() {
        // Arrange
        let directory = temporary_directory("missing");

        // Act
        let loaded = load_from(&directory.join("tabs.json"));

        // Assert
        assert_eq!(loaded, Ok(None));
    }

    #[test]
    fn save_creates_the_directory_and_load_reads_it_back() {
        // Arrange
        let directory = temporary_directory("roundtrip");
        let path = directory.join("nested").join("tabs.json");

        // Act
        save_to(&path, r#"{"version":1,"tabs":[]}"#).unwrap();
        save_to(&path, r#"{"version":1,"tabs":[{"kind":"launcher"}]}"#).unwrap();
        let loaded = load_from(&path);

        // Assert
        assert_eq!(loaded, Ok(Some(r#"{"version":1,"tabs":[{"kind":"launcher"}]}"#.to_string())));
        assert!(!path.with_extension("json.tmp").exists(), "the temporary file is renamed away");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }
        let _ = std::fs::remove_dir_all(&directory);
    }
}
