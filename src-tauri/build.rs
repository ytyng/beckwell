use std::time::{SystemTime, UNIX_EPOCH};

fn main() {
    emit_build_time();

    // `crash_log.rs` と `notify.rs` が呼ぶ。target は build script の実行環境ではなくビルド対象で判定する
    // (universal ビルドは aarch64 / x86_64 をそれぞれ作る)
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

// About に出すビルド日時を `BECKWELL_BUILT_AT` (Unix 秒、UTC) として埋め込む (CYBERNEURA-DEV-1460)。
// 整形済みの文字列ではなく数値にするのは、表示するマシンのタイムゾーンで出すため
// (リリースは GitHub Actions = UTC でビルドする)
fn emit_build_time() {
    // 9999-12-30 23:59:59 UTC。ローカル時刻 (UTC+14 まで) にしても About の 4 桁の年に収まる上限。
    // もっと後ではページの Date / Intl が投げる
    const LATEST_SHOWABLE: u64 = 253_402_214_399;
    // 再現可能なビルドの慣習。設定されていればビルド日時とみなす
    println!("cargo:rerun-if-env-changed=SOURCE_DATE_EPOCH");
    let built_at = std::env::var("SOURCE_DATE_EPOCH")
        .ok()
        .and_then(|value| value.trim().parse::<u64>().ok())
        // 表示できない値は、読めない値と同じく無視して時計を使う
        .filter(|&value| value <= LATEST_SHOWABLE)
        .unwrap_or_else(|| {
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |since| since.as_secs())
        });
    println!("cargo:rustc-env=BECKWELL_BUILT_AT={built_at}");
    // tauri-build は設定ファイルなどにだけ rerun-if-changed を出すので、そのままだとソースだけを変えたビルドで
    // build.rs が再実行されず、古い日時が残る。リリースビルドでは存在しないパスを指定して毎回実行させる。
    // 開発ビルドでは出さない (毎回再コンパイルになるため。日時は古いことがある)
    if std::env::var("PROFILE").is_ok_and(|profile| profile == "release") {
        println!("cargo:rerun-if-changed=rerun-on-every-release-build");
    }
}
