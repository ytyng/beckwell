use std::time::{SystemTime, UNIX_EPOCH};

fn main() {
    emit_build_time();

    // Called by `crash_log.rs` and `notify.rs`. Decide by the build target, not the environment the
    // build script runs in (a universal build builds aarch64 / x86_64 separately)
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!("cargo:rerun-if-changed=src/macos/exception_guard.m");
        cc::Build::new()
            .file("src/macos/exception_guard.m")
            .flag("-fobjc-exceptions")
            .compile("beckwell_exception_guard");
        println!("cargo:rustc-link-lib=framework=AppKit");
        println!("cargo:rerun-if-changed=src/macos/notify.m");
        cc::Build::new()
            .file("src/macos/notify.m")
            .flag("-fobjc-exceptions")
            .compile("beckwell_notify");
        println!("cargo:rustc-link-lib=framework=UserNotifications");
    }

    tauri_build::build()
}

// Embeds the build date shown in About as `BECKWELL_BUILT_AT` (Unix seconds, UTC)
// (CYBERNEURA-DEV-1460). It is a number rather than a formatted string so that it is shown in the
// time zone of the machine displaying it (releases are built on GitHub Actions = UTC)
fn emit_build_time() {
    // 9999-12-30 23:59:59 UTC. The upper limit that still fits About's 4-digit year in local time
    // (up to UTC+14). Any later and the page's Date / Intl throw
    const LATEST_SHOWABLE: u64 = 253_402_214_399;
    // The convention for reproducible builds. If set, treat it as the build date
    println!("cargo:rerun-if-env-changed=SOURCE_DATE_EPOCH");
    let built_at = std::env::var("SOURCE_DATE_EPOCH")
        .ok()
        .and_then(|value| value.trim().parse::<u64>().ok())
        // A value that can't be displayed is ignored like an unreadable one, and the clock is used
        .filter(|&value| value <= LATEST_SHOWABLE)
        .unwrap_or_else(|| {
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |since| since.as_secs())
        });
    println!("cargo:rustc-env=BECKWELL_BUILT_AT={built_at}");
    // tauri-build emits rerun-if-changed only for things like config files, so as is, a build that
    // changes only sources doesn't rerun build.rs and the old date stays. For release builds, name
    // a path that doesn't exist so it runs every time. Not emitted for dev builds (it would
    // recompile every time; the date may be stale)
    if std::env::var("PROFILE").is_ok_and(|profile| profile == "release") {
        println!("cargo:rerun-if-changed=rerun-on-every-release-build");
    }
}
