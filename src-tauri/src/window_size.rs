// The size of the main window, kept for the next launch in `window.json` next to the config file.
// The position is not kept: the OS places the window as before
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};

const FILE_NAME: &str = "window.json";
// A broken file must not open a window too small to grab
const MIN_SIZE: f64 = 200.0;
// Far larger than any screen. Above it, Tauri's own arithmetic on Windows overflows before `preventOverflow`
const MAX_SIZE: f64 = 20_000.0;

/// The content area in logical pixels, like `width` / `height` in tauri.conf.json
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
struct WindowSize {
    width: f64,
    height: f64,
}

/// The last size in this run. None until the window is resized
#[derive(Default)]
pub struct WindowSizeState(Mutex<Option<WindowSize>>);

fn state_path() -> Option<PathBuf> {
    crate::config_path().map(|path| path.with_file_name(FILE_NAME))
}

fn load_from(path: &Path) -> Option<WindowSize> {
    let size: WindowSize = serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()?;
    let usable = MIN_SIZE..=MAX_SIZE;
    (usable.contains(&size.width) && usable.contains(&size.height)).then_some(size)
}

/// Puts the kept size into the configuration, so that the window is created with it. `preventOverflow`
/// in tauri.conf.json makes it fit when the screen is smaller than last time
pub fn apply(config: &mut tauri::Config) {
    let Some(size) = state_path().and_then(|path| load_from(&path)) else {
        return;
    };
    if let Some(window) = config.app.windows.iter_mut().find(|window| window.label == "main") {
        window.width = size.width;
        window.height = size.height;
    }
}

/// Called each time the main window is resized. At quit it can be minimized (the close button does
/// that outside macOS) or in full screen, so the size cannot be read only then
pub fn resized(window: &tauri::WebviewWindow, size: &tauri::PhysicalSize<u32>) {
    // On macOS a zoomed window is an ordinary large one. On Windows, a window created with the size of
    // a maximized one would be too large for the screen
    let maximized = !cfg!(target_os = "macos") && window.is_maximized().unwrap_or(false);
    if maximized || window.is_minimized().unwrap_or(false) || window.is_fullscreen().unwrap_or(false) {
        return;
    }
    let Ok(scale) = window.scale_factor() else {
        return;
    };
    let size = size.to_logical::<f64>(scale);
    *window.state::<WindowSizeState>().0.lock().unwrap() = Some(WindowSize { width: size.width, height: size.height });
}

/// Called when the app quits
pub fn save(app_handle: &AppHandle) {
    let size = *app_handle.state::<WindowSizeState>().0.lock().unwrap();
    let (Some(size), Some(path)) = (size, state_path()) else {
        return;
    };
    let result = serde_json::to_string(&size).map_err(|e| e.to_string()).and_then(|json| crate::tab_state::save_to(&path, &json));
    if let Err(e) = result {
        eprintln!("[window size] {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::{load_from, WindowSize};

    fn load(name: &str, content: &str) -> Option<WindowSize> {
        let path = std::env::temp_dir().join(format!("beckwell-window-size-{name}-{}.json", std::process::id()));
        std::fs::write(&path, content).unwrap();
        let loaded = load_from(&path);
        std::fs::remove_file(&path).unwrap();
        loaded
    }

    #[test]
    fn reads_back_the_saved_size() {
        let size = WindowSize { width: 1234.5, height: 800.0 };
        assert_eq!(load("saved", &serde_json::to_string(&size).unwrap()), Some(size));
    }

    #[test]
    fn ignores_a_broken_or_unusable_size() {
        assert_eq!(load("broken", "{\"width\": 900"), None);
        assert_eq!(load("empty", "{}"), None);
        assert_eq!(load("tiny", "{\"width\": 900, \"height\": 0}"), None);
        assert_eq!(load("huge", "{\"width\": 900, \"height\": 1e30}"), None);
        assert_eq!(load_from(std::path::Path::new("/nonexistent/window.json")), None);
    }
}
