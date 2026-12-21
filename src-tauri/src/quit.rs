//! ⌘Q asks before quitting (macOS only; ported from cyberneura/dagscape's `quit.rs` by way of
//! cyberneura/astragal).
//!
//! - ⌘Q shows a "Quit Beckwell?" sheet on the main window (brought back first if the app is
//!   hidden). Quit, or a second ⌘Q in the main window while the sheet is up, quits. Every tab
//!   closes with the app, so a slip of the finger next to ⌘W must not take them all down.
//! - Choosing `Quit Beckwell` in the app menu with the mouse quits without asking.
//!
//! The Dock's Quit, logging out and shutting down go through `terminate:` and are not affected.

use std::cell::Cell;
use std::ptr::{null_mut, NonNull};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use block2::RcBlock;
use objc2::MainThreadMarker;
use objc2_app_kit::{NSEvent, NSEventMask, NSEventModifierFlags, NSWindow};
use tauri::menu::MenuItem;
use tauri::{AppHandle, Manager, WebviewWindow};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};

pub const MENU_ID: &str = "app_menu_quit";

/// kVK_ANSI_Q: the Q position, which is Q in the QWERTY layer that non-Latin layouts switch to
/// while ⌘ is held
const KEY_CODE_Q: u16 = 12;

/// Replaces the predefined Quit item, which sends `terminate:` straight to NSApp and cannot tell
/// a click from ⌘Q. It has no shortcut on purpose: a ⌘Q the monitor below does not see (a menu
/// being tracked, a monitor that failed to install) then does nothing instead of quitting
/// without asking.
pub fn menu_item(app: &tauri::App) -> tauri::Result<MenuItem<tauri::Wry>> {
    let label = format!("Quit {}", app.package_info().name);
    MenuItem::with_id(app, MENU_ID, label, true, None::<&str>)
}

/// Must run on the main thread. AppKit calls local monitors from `-[NSApplication sendEvent:]`,
/// on the main thread and before key equivalents reach the menu or the WebView, and returning
/// nil drops the event (the page has no binding for ⌘Q).
pub fn watch_command_q(app: &AppHandle) {
    // 0 = not asking; otherwise the number of the question that is up. Numbered so that the answer
    // to an earlier question (which arrives on another thread, later) cannot clear a newer one
    let asking = Arc::new(AtomicU64::new(0));
    // A block is called through a shared reference, so the counter is a Cell (main thread only)
    let questions = Cell::new(0u64);
    let app = app.clone();
    let handler = RcBlock::new(move |event: NonNull<NSEvent>| -> *mut NSEvent {
        // SAFETY: AppKit hands the monitor a valid event for the duration of the call
        let key = unsafe { event.as_ref() };
        if !is_command_q(key) {
            return event.as_ptr();
        }
        // Holding ⌘Q must not answer the question it has just asked
        if key.isARepeat() {
            return null_mut();
        }
        let Some(main) = app.get_webview_window("main") else {
            // main is hidden on close, never destroyed; without it there is nowhere to ask
            return null_mut();
        };
        if asking.load(Ordering::Acquire) != 0 {
            // The app was hidden (⌘H) with the question on main: bring it back with its sheet
            // instead of leaving a ⌘Q that does nothing
            if !main.is_visible().unwrap_or(true) {
                present(&app, &main);
                return null_mut();
            }
            // The answer to the sheet reaches `ask`'s callback on another thread after the sheet
            // has closed. A ⌘Q in between must not count as agreeing to a sheet the user has just
            // cancelled, so the second ⌘Q quits only while the sheet is still on main, and only
            // when it was pressed in main or its sheet. (AppKit may still be taking the sheet down
            // just after Cancel, as in astragal; that window is a few frames.)
            match has_sheet(&main) {
                Some(true) => {
                    if sent_to(key, &main) {
                        app.exit(0);
                    }
                    return null_mut();
                }
                // No sheet although a question is marked up: either the answer is on its way, or
                // the sheet never appeared (its callback will not come). Ask again rather than
                // leaving ⌘Q dead until a restart
                Some(false) => {}
                None => return null_mut(),
            }
        } else if has_sheet(&main) == Some(true) {
            // A sheet that is already up (a folder picker) would hide this one behind it, and a
            // second ⌘Q would then quit without the question ever being seen
            return null_mut();
        }
        let question = questions.get() + 1;
        questions.set(question);
        asking.store(question, Ordering::Release);
        ask(&app, &main, asking.clone(), question);
        null_mut()
    });
    // SAFETY: called on the main thread (from setup); the handler returns the event or nil
    let monitor = unsafe {
        NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::KeyDown, &handler)
    };
    match monitor {
        // The monitor has to live as long as the app, so its token is never released
        Some(monitor) => std::mem::forget(monitor),
        None => eprintln!("beckwell: could not watch for ⌘Q; only the Quit menu item quits"),
    }
}

/// Reads the character ⌘ produces, as the menu does: without modifiers, "Dvorak - QWERTY ⌘" gives
/// `'` on the Q key and `q` on the X key. Layouts whose ⌘ layer is not ASCII are matched by position.
fn is_command_q(event: &NSEvent) -> bool {
    let held = event.modifierFlags()
        & (NSEventModifierFlags::Command
            | NSEventModifierFlags::Shift
            | NSEventModifierFlags::Option
            | NSEventModifierFlags::Control);
    // Shift-⌘Q is the system's Log Out and Option-⌘Q is AppKit's Quit and Keep Windows
    if held != NSEventModifierFlags::Command {
        return false;
    }
    match event.characters().map(|chars| chars.to_string()) {
        Some(chars) if chars.is_ascii() => chars.eq_ignore_ascii_case("q"),
        _ => event.keyCode() == KEY_CODE_Q,
    }
}

/// Whether the key event went to the window or to a sheet on it
fn sent_to(event: &NSEvent, window: &WebviewWindow) -> bool {
    // The monitor runs on the main thread (see `watch_command_q`)
    let Some(mtm) = MainThreadMarker::new() else {
        return false;
    };
    let Ok(pointer) = window.ns_window() else {
        return false;
    };
    let Some(target) = event.window(mtm) else {
        return false;
    };
    let is_window = |w: &NSWindow| std::ptr::eq(w as *const NSWindow, pointer as *const NSWindow);
    is_window(&target)
        || target
            .sheetParent()
            .is_some_and(|parent| is_window(&parent))
}

/// Whether the window has a sheet on it
fn has_sheet(window: &WebviewWindow) -> Option<bool> {
    let pointer = window.ns_window().ok()?;
    // SAFETY: ns_window() returns the window's live NSWindow, and this runs on the main thread
    let window = unsafe { &*(pointer as *const NSWindow) };
    Some(window.attachedSheet().is_some())
}

/// Shows main the way the Dock icon does (the close button hides the whole app)
fn present(app: &AppHandle, main: &WebviewWindow) {
    let _ = app.show();
    let _ = main.unminimize();
    let _ = main.show();
    let _ = main.set_focus();
}

fn ask(app: &AppHandle, main: &WebviewWindow, asking: Arc<AtomicU64>, question: u64) {
    present(app, main);
    let name = app.package_info().name.clone();
    let quitting = app.clone();
    app.dialog()
        .message("All tabs will close. Press ⌘Q again to quit.")
        .title(format!("Quit {name}?"))
        .kind(MessageDialogKind::Info)
        .buttons(MessageDialogButtons::OkCancelCustom(
            "Quit".into(),
            "Cancel".into(),
        ))
        // A sheet on main; without a parent rfd shows a system alert that is not tied to the
        // window and can open on another display
        .parent(main)
        .show(move |quit| {
            // After Quit, `asking` stays set while the app exits, so a ⌘Q on the way does not
            // open the sheet again. Cancel clears only this question, not one asked since
            if quit {
                quitting.exit(0);
            } else {
                let _ = asking.compare_exchange(question, 0, Ordering::AcqRel, Ordering::Acquire);
            }
        });
}
