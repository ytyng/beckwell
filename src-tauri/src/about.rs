//! The version and build date shown on the About screen (`AboutModal.svelte`)
//! (CYBERNEURA-DEV-1460).
//!
//! The standard macOS About panel can only show a single `Version X (Y)` line and has no room for a
//! second line with the build date, so About in the app menu opens the frontend's screen instead.

use serde::Serialize;

/// When this binary was built (Unix seconds, UTC). Embedded by build.rs
const BUILT_AT: &str = env!("BECKWELL_BUILT_AT");

/// [`BUILT_AT`] as a number. The page converts it to the local time of the machine showing it
pub fn built_at() -> i64 {
    BUILT_AT.parse().unwrap_or_default()
}

/// The abbreviation in the system tzdata for the local time zone at `epoch` (`JST`, `PDT`; a number
/// such as `+04` in regions that have no letter abbreviation).
///
/// Not asked of the WebView's `Intl`. `Intl` only knows the abbreviations commonly used in the
/// display language, so on a Mac set to English (Asia/Tokyo) it gives `GMT+9`.
#[cfg(unix)]
pub fn zone_abbreviation(epoch: i64) -> Option<String> {
    let time = epoch as libc::time_t;
    // SAFETY: `tm` is plain data for which all-zero bits are a valid value, and `localtime_r` only
    // writes to it
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: both pointers are valid for the duration of the call
    if unsafe { libc::localtime_r(&time, &mut tm) }.is_null() || tm.tm_zone.is_null() {
        return None;
    }
    // SAFETY: `localtime_r` puts a NUL-terminated name from the C library's tzdata in `tm_zone`.
    // That area is a fixed-length buffer that is never freed and always ends with NUL. If another
    // thread re-reads the time zone at the same time the contents may change (a different name, or
    // one `to_str` rejects), but the read stays inside the buffer. The name is copied right away
    let name = unsafe { std::ffi::CStr::from_ptr(tm.tm_zone) }
        .to_str()
        .ok()?
        .trim();
    (!name.is_empty()).then(|| name.to_string())
}

/// Windows time zones have no abbreviation. The page substitutes the WebView's (`Intl`) name
#[cfg(not(unix))]
pub fn zone_abbreviation(_epoch: i64) -> Option<String> {
    None
}

#[derive(Serialize)]
pub struct AboutInfo {
    /// The version in tauri.conf.json
    version: String,
    /// Build date (Unix seconds, UTC). The page shows it in local time
    built_at: i64,
    /// The abbreviation of the local time zone at that date. None when the OS has none (Windows)
    zone: Option<String>,
}

#[tauri::command]
pub fn about_info(app: tauri::AppHandle) -> AboutInfo {
    let built_at = built_at();
    AboutInfo {
        version: app.package_info().version.to_string(),
        built_at,
        zone: zone_abbreviation(built_at),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_build_script_embeds_the_build_time_as_a_number() {
        assert!(BUILT_AT.parse::<i64>().is_ok(), "{BUILT_AT}");
    }

    #[cfg(unix)]
    #[test]
    fn the_time_zone_has_a_short_name_without_spaces() {
        let zone =
            zone_abbreviation(1_800_000_000).expect("the C library names the local time zone");
        // Which abbreviation depends on the machine, but it is not a long name ("Japan Standard
        // Time")
        assert!(
            !zone.is_empty() && !zone.contains(char::is_whitespace),
            "{zone}"
        );
    }
}
