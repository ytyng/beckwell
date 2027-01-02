//! Windows that show one file of a project, or of the folder of a chat (the page is `src/routes/preview`). Their capability is
//! `capabilities/preview.json`.

use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

const LABEL_PREFIX: &str = "preview-";

fn page(target: &str, folder: Option<&str>, path: &str) -> String {
    let query = tauri::Url::parse_with_params("http://localhost/", [("target", target), ("path", path)].into_iter().chain(folder.map(|folder| ("folder", folder)))).expect("a fixed URL");
    format!("preview?{}", query.query().unwrap_or_default())
}

/// Opens the file (`path` below `folder`, or below the projects folder) in a window of its own, or brings the window that shows it to the front.
// Creating a window in a synchronous command deadlocks on Windows
#[tauri::command]
pub async fn open_preview_window(app_handle: AppHandle, target: String, folder: Option<String>, path: String) -> Result<(), String> {
    let label = format!("{LABEL_PREFIX}{}", crate::projects::content_hash(&format!("{target}\0{}\0{path}", folder.as_deref().unwrap_or("\0"))));
    if let Some(window) = app_handle.get_webview_window(&label) {
        let _ = window.unminimize();
        let _ = window.show();
        return window.set_focus().map_err(|e| e.to_string());
    }
    let name = path.rsplit('/').next().unwrap_or_default();
    WebviewWindowBuilder::new(&app_handle, &label, WebviewUrl::App(page(&target, folder.as_deref(), &path).into()))
        .title(name)
        .inner_size(760.0, 800.0)
        .theme(Some(tauri::Theme::Dark))
        .background_color(tauri::window::Color(0x1a, 0x1a, 0x1a, 0xff))
        .build()
        .map(|_| ())
        .map_err(|e| format!("Failed to open a window: {e}"))
}

/// The preview window in front
pub fn focused(app_handle: &AppHandle) -> Option<WebviewWindow> {
    app_handle.webview_windows().into_iter().find(|(label, window)| label.starts_with(LABEL_PREFIX) && window.is_focused().unwrap_or(false)).map(|(_, window)| window)
}

/// Asks the preview window in front to close (it may have unsaved edits). False when none is.
pub fn close_focused(app_handle: &AppHandle) -> bool {
    focused(app_handle).is_some_and(|window| window.close().is_ok())
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_path_cannot_change_the_page() {
        assert_eq!(super::page("local", None, "20260101-a/b c&target=x#?.md"), "preview?target=local&path=20260101-a%2Fb+c%26target%3Dx%23%3F.md");
        assert_eq!(super::page("local", Some("/a b"), "c.md"), "preview?target=local&path=c.md&folder=%2Fa+b");
    }
}
