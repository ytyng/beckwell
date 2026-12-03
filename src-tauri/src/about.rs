//! About の画面 (`AboutModal.svelte`) に出すバージョンとビルド日時 (CYBERNEURA-DEV-1460)。
//!
//! macOS 標準の About パネルは `Version X (Y)` の 1 行しか出せず、ビルド日時の 2 行目を置けないので、
//! アプリのメニューの About はフロントの画面を開く。

use serde::Serialize;

/// このバイナリをビルドした日時 (Unix 秒、UTC)。build.rs が埋め込む
const BUILT_AT: &str = env!("BECKWELL_BUILT_AT");

/// [`BUILT_AT`] を数値で。ページが表示するマシンのローカル時刻に変換する
pub fn built_at() -> i64 {
    BUILT_AT.parse().unwrap_or_default()
}

/// `epoch` の時点でのローカルのタイムゾーンの、システムの tzdata にある略称 (`JST`、`PDT`。文字の略称が無い
/// 地域では `+04` のような数字)。
///
/// WebView の `Intl` には聞かない。`Intl` は表示言語でよく使う略称しか持たず、英語表示の Mac (Asia/Tokyo) では
/// `GMT+9` になる。
#[cfg(unix)]
pub fn zone_abbreviation(epoch: i64) -> Option<String> {
    let time = epoch as libc::time_t;
    // SAFETY: `tm` は全ビット 0 が正しい値になる素のデータで、`localtime_r` はそこへ書くだけ
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: どちらのポインタも呼び出しの間は有効
    if unsafe { libc::localtime_r(&time, &mut tm) }.is_null() || tm.tm_zone.is_null() {
        return None;
    }
    // SAFETY: `localtime_r` は `tm_zone` に C ライブラリの tzdata の中の NUL 終端の名前を入れる。その領域は
    // 解放されない固定長のバッファで常に NUL で終わる。別のスレッドが同時にタイムゾーンを読み直すと中身が
    // 変わりうる (名前が違う、`to_str` が弾く) が、読む範囲はバッファの中に収まる。名前はすぐに複製する
    let name = unsafe { std::ffi::CStr::from_ptr(tm.tm_zone) }
        .to_str()
        .ok()?
        .trim();
    (!name.is_empty()).then(|| name.to_string())
}

/// Windows のタイムゾーンには略称が無い。ページが WebView (`Intl`) の名前で代える
#[cfg(not(unix))]
pub fn zone_abbreviation(_epoch: i64) -> Option<String> {
    None
}

#[derive(Serialize)]
pub struct AboutInfo {
    /// tauri.conf.json の version
    version: String,
    /// ビルド日時 (Unix 秒、UTC)。ページがローカル時刻で出す
    built_at: i64,
    /// その日時でのローカルのタイムゾーンの略称。OS が持たない時 (Windows) は None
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
        // どの略称かはマシンによるが、長い名前 ("Japan Standard Time") ではない
        assert!(
            !zone.is_empty() && !zone.contains(char::is_whitespace),
            "{zone}"
        );
    }
}
