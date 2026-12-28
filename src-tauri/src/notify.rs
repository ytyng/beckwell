//! The command-line `--notify`. Shows an OS notification when a request to open a tab arrives.

use tauri::AppHandle;

use crate::cli::{agent_name, TabRequest};

// The OS also truncates long text, but --summary arrives with no length limit
const TITLE_MAX_CHARS: usize = 100;
const BODY_MAX_CHARS: usize = 300;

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

/// Failure to show it is not reported to the caller (opening the tab continues)
#[cfg(target_os = "macos")]
pub fn show(_app: &AppHandle, title: &str, body: &str) {
    use std::ffi::{c_char, CString};
    extern "C" {
        fn beckwell_notify(title: *const c_char, body: *const c_char);
    }
    let (Ok(title), Ok(body)) = (CString::new(title), CString::new(body)) else {
        return;
    };
    // SAFETY: the strings are used only during the call and are copied into NSString on the other
    // side
    unsafe { beckwell_notify(title.as_ptr(), body.as_ptr()) };
}

#[cfg(not(target_os = "macos"))]
pub fn show(app: &AppHandle, title: &str, body: &str) {
    use tauri_plugin_notification::NotificationExt;
    // The plugin shows it in a separate task and discards that failure, so only some of them reach
    // here
    if let Err(e) = app.notification().builder().title(title).body(body).show() {
        eprintln!("Could not show the notification: {}", e);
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
