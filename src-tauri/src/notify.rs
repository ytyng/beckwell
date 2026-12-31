//! OS notifications: the command-line `--notify` (a request to open a tab arrived), and chat tabs that
//! need the user while they are not looking (CYBERNEURA-DEV-1708; `chat/attention.ts` decides when).

use serde::{Deserialize, Serialize};
use tauri::AppHandle;

use crate::cli::{agent_name, TabRequest};

// The OS also truncates long text, but --summary arrives with no length limit
const TITLE_MAX_CHARS: usize = 100;
const BODY_MAX_CHARS: usize = 300;

/// `notifications` in config.yaml: which notifications chat tabs show. Both are on by default
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct NotificationsConfig {
    /// A permission request or a question is waiting for an answer
    pub waiting: bool,
    /// The reply ended
    pub finished: bool,
}

impl Default for NotificationsConfig {
    fn default() -> Self {
        Self { waiting: true, finished: true }
    }
}

/// What happened in a chat tab (`Attention` in `chat/attention.ts`)
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Attention {
    Finished,
    Waiting,
}

/// Tells that a chat tab needs the user. Clicking it brings that tab to the front
#[tauri::command]
pub async fn notify_agent(app: AppHandle, tab_id: u32, tab_name: String, attention: Attention) {
    let (title, body) = attention_text(&tab_name, attention);
    show(&app, &title, body, Some(tab_id));
}

/// Only the tab's name and what happened (the same rule as `notification_text`: no conversation, no
/// command to be permitted)
fn attention_text(tab_name: &str, attention: Attention) -> (String, &'static str) {
    let name = one_line(tab_name, TITLE_MAX_CHARS);
    let title = if name.is_empty() { "Beckwell".to_string() } else { name };
    let body = match attention {
        Attention::Finished => "Finished",
        Attention::Waiting => "Waiting for your answer",
    };
    (title, body)
}

/// A chat tab's notification was clicked. Shows the window (it may be hidden or minimized) and has the
/// page switch to the tab. A tab closed in the meantime is ignored by the page
fn open_clicked_tab(app: &AppHandle, tab_id: u32) {
    use tauri::{Emitter, Manager};
    #[cfg(target_os = "macos")]
    let _ = app.show();
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
    let _ = app.emit("notification_clicked", tab_id);
}

/// The notification's title and body. The message content is not included (notifications stay in
/// Notification Center and also show on the lock screen)
pub fn notification_text(request: &TabRequest) -> (String, String) {
    let given = |value: &Option<String>, max_chars| {
        value.as_deref().map(|text| one_line(text, max_chars)).filter(|text| !text.is_empty())
    };
    let title = given(&request.title, TITLE_MAX_CHARS).unwrap_or_else(|| "Beckwell".to_string());
    let body = given(&request.summary, BODY_MAX_CHARS).unwrap_or_else(|| {
        let mut text = format!("Opened a new tab: {} on {}", agent_name(request.agent), request.target);
        if let Some(cwd) = &request.cwd {
            text.push_str(&format!(" ({})", cwd));
        }
        one_line(&text, BODY_MAX_CHARS)
    });
    (title, body)
}

// Control characters are treated as whitespace too (same as formatting tab names. NUL can't be
// passed in a C string either)
fn one_line(text: &str, max_chars: usize) -> String {
    let text = text
        .split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if text.chars().count() <= max_chars {
        return text;
    }
    text.chars().take(max_chars - 1).chain(std::iter::once('…')).collect()
}

/// Failure to show it is not reported to the caller (opening the tab continues). `tab` is the chat tab
/// a click opens; without it a click only brings the app to the front, as the OS does by itself
#[cfg(target_os = "macos")]
pub fn show(app: &AppHandle, title: &str, body: &str, tab: Option<u32>) {
    use std::ffi::{c_char, CString};
    use std::sync::OnceLock;
    static APP: OnceLock<AppHandle> = OnceLock::new();
    extern "C" fn clicked(tab_id: i64) {
        if let (Some(app), Ok(tab_id)) = (APP.get(), u32::try_from(tab_id)) {
            open_clicked_tab(app, tab_id);
        }
    }
    extern "C" {
        // A negative tab_id means the notification belongs to no tab
        fn beckwell_notify(title: *const c_char, body: *const c_char, tab_id: i64, on_click: extern "C" fn(i64));
    }
    let _ = APP.set(app.clone());
    let (Ok(title), Ok(body)) = (CString::new(title), CString::new(body)) else {
        return;
    };
    // SAFETY: the strings are used only during the call and are copied into NSString on the other
    // side
    unsafe { beckwell_notify(title.as_ptr(), body.as_ptr(), tab.map_or(-1, i64::from), clicked) };
}

#[cfg(not(target_os = "macos"))]
pub fn show(app: &AppHandle, title: &str, body: &str, tab: Option<u32>) {
    use tauri_plugin_notification::NotificationExt;
    let mut notification = app.notification().builder().title(title).body(body);
    if let Some(tab_id) = tab {
        notification = notification.extra(TAB_EXTRA, tab_id);
    }
    // The plugin shows it in a separate task and discards that failure, so only some of them reach
    // here
    if let Err(e) = notification.show() {
        eprintln!("Could not show the notification: {}", e);
    }
}

/// The chat tab a notification belongs to, in the plugin's extra data
#[cfg(not(target_os = "macos"))]
const TAB_EXTRA: &str = "tab";

/// Receives the clicks. Called once at startup: the plugin reports them only for notifications shown
/// after this. On Windows a click is reported only while the banner is on screen, not from the
/// notification center
#[cfg(not(target_os = "macos"))]
pub fn watch_clicks(app: &AppHandle) {
    use tauri_plugin_notification::NotificationExt;
    let handle = app.clone();
    let watched = app.notification().on_action(move |performed| {
        let tab = performed.notification().and_then(|n| n.extra().get(TAB_EXTRA)?.as_u64());
        if let Some(tab_id) = tab.and_then(|id| u32::try_from(id).ok()) {
            open_clicked_tab(&handle, tab_id);
        }
    });
    if let Err(e) = watched {
        eprintln!("Could not watch notification clicks: {}", e);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::target::Agent;
    use crate::TabMode;

    fn request() -> TabRequest {
        TabRequest {
            target: "local".to_string(),
            mode: TabMode::Chat,
            agent: Agent::Claude,
            message: Some("the secret plan".to_string()),
            submit: true,
            notify: true,
            cwd: Some("/work/app".to_string()),
            project: false,
            resume: None,
            ask_permissions: false,
            from_top: false,
            title: None,
            summary: None,
        }
    }

    #[test]
    fn title_and_summary_become_the_notification() {
        // Arrange
        let request = TabRequest {
            title: Some(" WAF\n#126 ".to_string()),
            summary: Some("Checks\nthe anomaly".to_string()),
            ..request()
        };

        // Act
        let text = notification_text(&request);

        // Assert
        assert_eq!(text, ("WAF #126".to_string(), "Checks the anomaly".to_string()));
    }

    #[test]
    fn the_default_text_says_where_the_tab_runs_without_the_message() {
        // Act
        let (title, body) = notification_text(&request());

        // Assert
        assert_eq!(title, "Beckwell");
        assert_eq!(body, "Opened a new tab: claude on local (/work/app)");
    }

    #[test]
    fn a_chat_tab_notification_has_only_its_name_and_what_happened() {
        assert_eq!(attention_text(" Fix\nlogin ", Attention::Finished), ("Fix login".to_string(), "Finished"));
        assert_eq!(attention_text("", Attention::Waiting), ("Beckwell".to_string(), "Waiting for your answer"));
    }

    #[test]
    fn long_text_is_cut_by_characters() {
        assert_eq!(one_line("日本語です", 5), "日本語です");
        assert_eq!(one_line("日本語ですよ", 5), "日本語で…");
        assert_eq!(one_line("\u{1}a\0b\u{1b}", 5), "a b");
    }

    #[test]
    fn text_of_only_control_characters_counts_as_not_given() {
        // Arrange
        let request = TabRequest {
            title: Some("\u{1}".to_string()),
            summary: Some("\u{1b}".to_string()),
            ..request()
        };

        // Act
        let (title, body) = notification_text(&request);

        // Assert
        assert_eq!(title, "Beckwell");
        assert!(body.starts_with("Opened a new tab: claude"));
    }
}
