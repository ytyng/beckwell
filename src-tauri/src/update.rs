// Check for Updates… (tauri-plugin-updater, Rust only: the webview has no updater permission).
// There is no automatic check; the menu item is the only way in.
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use tauri::menu::MenuItem;
use tauri::{AppHandle, Manager, Runtime};
use tauri_plugin_dialog::{DialogExt, MessageDialogBuilder, MessageDialogButtons, MessageDialogKind};
use tauri_plugin_updater::UpdaterExt;

pub const MENU_ID: &str = "check_for_updates";
const IDLE_LABEL: &str = "Check for Updates…";
// The plugin has no timeout by default, so a stalled connection leaves the menu disabled for good.
// reqwest's timeout covers the whole request until the body is read, so the download one is long
// enough to finish on a slow line
const CHECK_TIMEOUT: Duration = Duration::from_secs(30);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(15 * 60);

// Set once the new version is installed; RunEvent::Exit then starts it (see `relaunch_if_installed`)
static RELAUNCH: AtomicBool = AtomicBool::new(false);

/// The menu item doubles as the progress display: nothing else is on screen during the download,
/// and keeping it disabled stops a second run from starting
struct UpdateMenu<R: Runtime> {
    item: MenuItem<R>,
    busy: AtomicBool,
}

impl<R: Runtime> UpdateMenu<R> {
    fn show(&self, text: &str, enabled: bool) {
        let _ = self.item.set_text(text);
        let _ = self.item.set_enabled(enabled);
    }
}

/// What restarting would stop, counted from the backend's own process lists
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Running {
    pub agents: usize,
    pub terminals: usize,
}

impl Running {
    fn any(self) -> bool {
        self.agents + self.terminals > 0
    }

    /// Something was started that the last question did not mention
    fn grew_since(self, asked: Running) -> bool {
        self.agents > asked.agents || self.terminals > asked.terminals
    }
}

/// Without a parent, macOS shows a CFUserNotification system alert at a place unrelated to the
/// Beckwell window (sometimes on another display). The close button hides the whole app, and a
/// sheet on a hidden window is never seen (the menu item would stay disabled behind it), so the
/// window is brought back first
fn message<R: Runtime>(app: &AppHandle<R>, text: String) -> MessageDialogBuilder<R> {
    let builder = app.dialog().message(text);
    match app.get_webview_window("main") {
        Some(window) => {
            #[cfg(target_os = "macos")]
            let _ = app.show();
            let _ = window.unminimize();
            let _ = window.show();
            let _ = window.set_focus();
            builder.parent(&window)
        }
        None => builder,
    }
}

pub fn menu_item<R: Runtime, M: Manager<R>>(manager: &M) -> tauri::Result<MenuItem<R>> {
    let item = MenuItem::with_id(manager, MENU_ID, IDLE_LABEL, true, None::<&str>)?;
    manager.manage(UpdateMenu {
        item: item.clone(),
        busy: AtomicBool::new(false),
    });
    Ok(item)
}

pub fn check(app: &AppHandle) {
    let Some(state) = app.try_state::<UpdateMenu<tauri::Wry>>() else {
        return;
    };
    // Clicks queued before the item was disabled must not start a second run
    if state.busy.swap(true, Ordering::AcqRel) {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let outcome = run(&app).await;
        let state = app.state::<UpdateMenu<tauri::Wry>>();
        state.show(IDLE_LABEL, true);
        state.busy.store(false, Ordering::Release);
        if let Err(message) = outcome {
            self::message(&app, message)
                .title("Could not update Beckwell")
                .kind(MessageDialogKind::Error)
                .show(|_| {});
        }
    });
}

/// Every tab's agent or shell is a child process of this one and ends with it. Restoring the tabs
/// afterwards brings back the conversations and drafts, not a reply or a command that was running
fn question(new: &str, current: &str, running: Running, restore_tabs: bool, downloaded: bool) -> String {
    let mut text = format!("Beckwell {new} is available. You have {current}.\n\n");
    if running.any() {
        let mut parts = Vec::new();
        if running.agents > 0 {
            parts.push(plural(running.agents, "agent", "agents"));
        }
        if running.terminals > 0 {
            parts.push(plural(running.terminals, "terminal", "terminals"));
        }
        text.push_str(&format!(
            "Restarting stops what is running in your tabs ({}). An agent that is replying or \
             running a tool is cut off, and commands running in terminals end (persistent \
             sessions keep running on their server and reconnect).\n\n",
            parts.join(" and ")
        ));
        text.push_str(if restore_tabs {
            "The tabs reopen after the restart: chat tabs continue their conversations, and \
             terminal tabs start a new shell.\n\n"
        } else {
            "Tab restore is turned off in the settings, so the tabs do not reopen.\n\n"
        });
    }
    text.push_str(if downloaded {
        "Install it and restart Beckwell now?"
    } else {
        "Download it, install it and restart Beckwell now?"
    });
    text
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

async fn ask(app: &AppHandle, text: String, running: Running) -> bool {
    let kind = if running.any() { MessageDialogKind::Warning } else { MessageDialogKind::Info };
    let dialog = message(app, text)
        .title("A new version of Beckwell is available")
        .kind(kind)
        .buttons(MessageDialogButtons::OkCancelCustom(
            "Install and Restart".into(),
            "Later".into(),
        ));
    tauri::async_runtime::spawn_blocking(move || dialog.blocking_show())
        .await
        .unwrap_or(false)
}

async fn run(app: &AppHandle) -> Result<(), String> {
    // Outside a .app the plugin installs over the executable's directory, which for
    // `pnpm tauri dev` is src-tauri/target/debug
    #[cfg(target_os = "macos")]
    {
        let in_bundle = std::env::current_exe()
            .and_then(|path| path.canonicalize())
            .is_ok_and(|path| crate::cli::app_bundle(&path).is_some());
        if !in_bundle {
            return Err("Updates can only be installed into Beckwell.app.".to_string());
        }
    }
    let state = app.state::<UpdateMenu<tauri::Wry>>();
    state.show("Checking for Updates…", false);

    let stopper = app.clone();
    let mut builder = app
        .updater_builder()
        .timeout(CHECK_TIMEOUT)
        // Windows only: the plugin starts the installer and calls process::exit, which skips
        // RunEvent::Exit. Agents get the same stop as on quit instead of being left running (they
        // are stopped even if the installer then fails to start; the question has said so)
        .on_before_exit(move || {
            crate::window_size::save(&stopper);
            crate::agent_process::stop_all_and_wait(&stopper)
        });
    // The plugin has the Windows installer relaunch with this process's arguments (`/R /ARGS …`),
    // and they cannot be replaced: a tab request from the command line (with --submit, a message
    // sent to an agent) would run a second time. Without its restart, a bare `/R` relaunches the
    // app with no arguments
    let windows_drop_args = cfg!(windows) && std::env::args_os().len() > 1;
    if windows_drop_args {
        builder = builder.installer_arg("/R");
    }
    let update = builder
        .build()
        .map_err(|e| format!("Could not check for updates: {e}"))?
        .check()
        .await
        .map_err(|e| format!("Could not check for updates: {e}"))?;
    let Some(mut update) = update else {
        let current = app.package_info().version.to_string();
        message(app, format!("Beckwell {current} is the newest version."))
            .title("You're up to date")
            .kind(MessageDialogKind::Info)
            .show(|_| {});
        return Ok(());
    };

    let restore_tabs = crate::restore_tabs_enabled();
    let asked = crate::running_sessions(app);
    if !ask(app, question(&update.version, &update.current_version, asked, restore_tabs, false), asked).await {
        return Ok(());
    }

    update.timeout = Some(DOWNLOAD_TIMEOUT);
    state.show("Downloading Update…", false);
    let mut received: u64 = 0;
    let mut shown_percent = None;
    let bytes = update
        .download(
            |chunk, total| {
                received += chunk as u64;
                let Some(total) = total.filter(|t| *t > 0) else {
                    return;
                };
                let percent = (received * 100 / total).min(100);
                if shown_percent != Some(percent) {
                    shown_percent = Some(percent);
                    state.show(&format!("Downloading Update… {percent}%"), false);
                }
            },
            || {},
        )
        .await
        .map_err(|e| format!("Could not download Beckwell {}: {e}", update.version))?;

    // The download can take minutes, and the tabs keep working meanwhile: ask again before
    // stopping anything the first question did not count
    let running = crate::running_sessions(app);
    if running.grew_since(asked) {
        state.show("Update Downloaded", false);
        if !ask(app, question(&update.version, &update.current_version, running, restore_tabs, true), running).await {
            return Ok(());
        }
    }

    state.show("Installing Update…", false);
    let update = if windows_drop_args {
        update.restart_after_install(false)
    } else {
        update
    };
    // On Windows this does not return: the plugin starts the NSIS installer and exits
    update
        .install(bytes)
        .map_err(|e| format!("Could not install Beckwell {}: {e}", update.version))?;

    RELAUNCH.store(true, Ordering::Release);
    app.exit(0);
    Ok(())
}

/// Called from RunEvent::Exit after the agents have been stopped. Starts the installed version
/// once this process has cleaned up: the single-instance socket goes away in
/// `cleanup_before_exit`, and a new process that still found it would hand its arguments to this
/// one and quit. The launch arguments are dropped, unlike `AppHandle::restart()`: a first launch
/// by `beckwell -p … --submit` would otherwise open that tab, and send its message, again on top
/// of the restored tabs
pub fn relaunch_if_installed(app: &AppHandle) {
    if !RELAUNCH.load(Ordering::Acquire) {
        return;
    }
    let mut env = app.env();
    env.args_os.truncate(1);
    app.cleanup_before_exit();
    tauri::process::restart(&env);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn question_without_running_tabs_only_asks() {
        let text = question("1.1.0", "1.0.0", Running { agents: 0, terminals: 0 }, true, false);
        assert!(text.starts_with("Beckwell 1.1.0 is available. You have 1.0.0."));
        assert!(!text.contains("Restarting stops"));
        assert!(text.ends_with("restart Beckwell now?"));
    }

    #[test]
    fn question_counts_what_restarting_stops() {
        let text = question("1.1.0", "1.0.0", Running { agents: 1, terminals: 2 }, true, false);
        assert!(text.contains("(1 agent and 2 terminals)"));
        assert!(text.contains("The tabs reopen"));
        let text = question("1.1.0", "1.0.0", Running { agents: 3, terminals: 0 }, false, true);
        assert!(text.contains("(3 agents)"));
        assert!(text.contains("do not reopen"));
        assert!(text.ends_with("Install it and restart Beckwell now?"));
    }

    #[test]
    fn asks_again_only_when_something_new_runs() {
        let asked = Running { agents: 2, terminals: 1 };
        assert!(!Running { agents: 2, terminals: 1 }.grew_since(asked));
        assert!(!Running { agents: 1, terminals: 0 }.grew_since(asked));
        assert!(Running { agents: 3, terminals: 0 }.grew_since(asked));
        assert!(Running { agents: 0, terminals: 2 }.grew_since(asked));
    }
}
