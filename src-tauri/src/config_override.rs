//! `config_override_command` (CYBERNEURA-DEV-1302)。
//!
//! config.yaml のトップレベルに `config_override_command: <コマンド>` を書くと、そのコマンドを
//! 実行し、stdout の YAML を config.yaml へ再帰的にマージする (取得側が優先。マッピング同士は
//! 中へ入って混ぜ、それ以外は丸ごと置き換える)。API キー (`tabSummary.apiKey`) 等を 1Password に
//! 置いたまま、config.yaml に平文を書かずに済ませるための仕組みで、Astragal / QuickLLM と同じ挙動:
//!
//! - シェルを介さない (shlex で argv に分解する。パイプ・リダイレクト・変数展開は無い)
//! - 60 秒でタイムアウトし、子プロセスを残さない
//! - GUI 起動時の最小の PATH に Homebrew の定番パスを補う
//! - 取得した YAML に `config_override_command` があっても再帰取得はしない
//!
//! 1Password は数秒かかり Touch ID も求めるので、結果はキャッシュする。ローカルの config.yaml の
//! 更新時刻が変わるか、Settings 画面で保存した時 (`invalidate`) に読み直す。失敗は 60 秒だけ
//! キャッシュする (連続でダイアログを出さないため)。取得に失敗した時はローカルの設定だけで動く
//! (エラーは `last_error` で Settings 画面に出す)。

use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

use serde_yaml::{Mapping, Value};

pub const CONFIG_OVERRIDE_COMMAND_KEY: &str = "config_override_command";

const OVERRIDE_COMMAND_TIMEOUT: Duration = Duration::from_secs(60);

/// 失敗をキャッシュしておく時間
const FAILURE_RETRY_INTERVAL: Duration = Duration::from_secs(60);

/// stderr をエラーに載せる上限 (文字数)
const STDERR_MAX_CHARS: usize = 500;

/// 取得した YAML。値を与えたキーは `leaf_paths(&overrides)` で引く。
#[derive(Clone)]
pub struct Fetched {
    pub overrides: Mapping,
}

struct CacheEntry {
    command: String,
    local_mtime: Option<SystemTime>,
    generation: u64,
    loaded_at: Instant,
    result: Result<Fetched, String>,
}

static CACHE: Mutex<Option<CacheEntry>> = Mutex::new(None);

/// キャッシュの世代。Settings 画面で保存したら進める。キャッシュのロックはコマンドの実行中
/// ずっと握られているので、ロックを取って捨てる方式だと、コマンドが認証待ちの間は保存が
/// 返らなくなる。世代なら待たずに無効にできる。
static GENERATION: AtomicU64 = AtomicU64::new(0);

pub fn invalidate() {
    GENERATION.fetch_add(1, Ordering::SeqCst);
}

fn local_mtime(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

fn entry_is_fresh(entry: &CacheEntry, command: &str, path: &Path) -> bool {
    entry.command == command
        && entry.local_mtime == local_mtime(path)
        && entry.generation == GENERATION.load(Ordering::SeqCst)
        && (entry.result.is_ok() || entry.loaded_at.elapsed() < FAILURE_RETRY_INTERVAL)
}

/// `command` を (キャッシュが古ければ) 実行して取得 YAML を返す。`path` はローカルの
/// config.yaml (更新時刻でキャッシュを無効にするため)。
pub fn fetch(command: &str, path: &Path) -> Result<Fetched, String> {
    fetch_with(command, path, false)
}

/// Settings 画面の Load / Retry 用。キャッシュ済みの失敗 (60 秒) は使わずに実行し直す
/// (1Password を解除した直後に再試行できるように)。成功のキャッシュはそのまま使う。
pub fn fetch_retrying_failure(command: &str, path: &Path) -> Result<Fetched, String> {
    fetch_with(command, path, true)
}

fn fetch_with(command: &str, path: &Path, retry_failure: bool) -> Result<Fetched, String> {
    let mut cache = CACHE.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(entry) = cache.as_ref() {
        if entry_is_fresh(entry, command, path) && !(retry_failure && entry.result.is_err()) {
            return entry.result.clone();
        }
    }
    // 実行の前に控える (実行中に保存されたら、この結果は次から使わない)
    let generation = GENERATION.load(Ordering::SeqCst);
    let mtime = local_mtime(path);
    let result = run_override_command(command, OVERRIDE_COMMAND_TIMEOUT).and_then(|yaml| {
        let overrides = parse_mapping(&yaml, &format!("{CONFIG_OVERRIDE_COMMAND_KEY}: {command}"))?;
        Ok(Fetched { overrides })
    });
    *cache = Some(CacheEntry {
        command: command.to_string(),
        local_mtime: mtime,
        generation,
        loaded_at: Instant::now(),
        result: result.clone(),
    });
    result
}

/// コマンドを実行も待機もせず、今のキャッシュだけを見る。
/// None = まだ読み込んでいない / 読み込み中 / 古い。
pub fn cached(command: &str, path: &Path) -> Option<Result<Fetched, String>> {
    let cache = CACHE.try_lock().ok()?;
    cache
        .as_ref()
        .filter(|entry| entry_is_fresh(entry, command, path))
        .map(|entry| entry.result.clone())
}

/// トップレベルの `config_override_command` (未設定なら None)。
/// キーがあるのに文字列でない・空の時はエラー (黙って無視すると、上書きが効かないまま
/// ローカルの設定で動いていることに気付けない)。
pub fn override_command(doc: &Mapping) -> Result<Option<String>, String> {
    let Some(value) = doc.get(CONFIG_OVERRIDE_COMMAND_KEY) else {
        return Ok(None);
    };
    let command = value
        .as_str()
        .map(str::trim)
        .ok_or_else(|| format!("{CONFIG_OVERRIDE_COMMAND_KEY} must be a string"))?;
    if command.is_empty() {
        return Err(format!("{CONFIG_OVERRIDE_COMMAND_KEY} is empty"));
    }
    Ok(Some(command.to_string()))
}

pub fn parse_mapping(text: &str, source: &str) -> Result<Mapping, String> {
    let value: Value = serde_yaml::from_str(text)
        .map_err(|e| format!("Failed to parse YAML from {source}: {e}"))?;
    match value {
        // 全行コメント / 空は「何も無い」として扱う
        Value::Null => Ok(Mapping::new()),
        Value::Mapping(mapping) => Ok(mapping),
        _ => Err(format!("{source} is not a YAML mapping")),
    }
}

/// 取得 YAML (over) をローカル設定 (base) へ再帰的にマージする。over 側が優先。
pub fn merge_mapping(base: &mut Mapping, over: &Mapping) {
    for (key, over_value) in over {
        match (base.get_mut(key), over_value) {
            (Some(Value::Mapping(base_map)), Value::Mapping(over_map)) => {
                merge_mapping(base_map, over_map);
            }
            _ => {
                base.insert(key.clone(), over_value.clone());
            }
        }
    }
}

/// mapping の葉のキーをドット区切りで並べる。`config_override_command` は数えない。
pub fn leaf_paths(doc: &Mapping) -> Vec<String> {
    fn walk(map: &Mapping, prefix: &str, out: &mut Vec<String>) {
        for (key, value) in map {
            let key = match key {
                Value::String(s) => s.clone(),
                Value::Number(n) => n.to_string(),
                Value::Bool(b) => b.to_string(),
                _ => continue,
            };
            if prefix.is_empty() && key == CONFIG_OVERRIDE_COMMAND_KEY {
                continue;
            }
            let path = if prefix.is_empty() {
                key
            } else {
                format!("{prefix}.{key}")
            };
            match value {
                Value::Mapping(child) if !child.is_empty() => walk(child, &path, out),
                _ => out.push(path),
            }
        }
    }
    let mut out = Vec::new();
    walk(doc, "", &mut out);
    out
}

/// コマンドをシェルを介さず実行して stdout を返す。エラーにはコマンドと stderr を載せ、
/// stdout (たいてい秘密) は載せない。
pub fn run_override_command(command: &str, timeout: Duration) -> Result<String, String> {
    let argv = shlex::split(command).ok_or_else(|| {
        format!("Failed to parse {CONFIG_OVERRIDE_COMMAND_KEY} (unbalanced quotes?): {command}")
    })?;
    let Some((program, args)) = argv.split_first() else {
        return Err(format!("{CONFIG_OVERRIDE_COMMAND_KEY} is empty"));
    };

    let mut cmd = Command::new(program);
    crate::target::hide_console(&mut cmd);
    cmd.args(args)
        // Finder / Dock から起動した GUI の PATH は最小構成で、Homebrew の op 等が見つからない
        .env("PATH", supplemented_path())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // 専用のプロセスグループで起動する。タイムアウトした時にコマンドが起動した孫までまとめて
    // 止めるため (子だけ止めても、パイプを継いだ孫が残ると読み取りのスレッドも終わらない)
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed to run {CONFIG_OVERRIDE_COMMAND_KEY}: {command}: {e}"))?;

    // パイプが埋まって子がブロックしないよう、待つ前から読み出しておく
    let mut stdout_pipe = child.stdout.take();
    let mut stderr_pipe = child.stderr.take();
    let (stdout_tx, stdout_rx) = std::sync::mpsc::channel();
    let (stderr_tx, stderr_rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = stdout_tx.send(read_all(&mut stdout_pipe));
    });
    std::thread::spawn(move || {
        let _ = stderr_tx.send(read_all(&mut stderr_pipe));
    });

    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if Instant::now() >= deadline {
                    // 認証待ちでハングした子を残すと、読み込みのたびに増える。孫も止める
                    kill_group(&mut child);
                    let _ = child.wait();
                    return Err(format!(
                        "{CONFIG_OVERRIDE_COMMAND_KEY} timed out ({}s): {command} \
                         (it may be waiting on a 1Password or other auth prompt)",
                        timeout.as_secs()
                    ));
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(e) => return Err(format!("Failed to wait for {command}: {e}")),
        }
    };

    // 読み切りも締め切りの内側で待つ。子が stdout を継いだ孫を残して先に終了すると、
    // パイプが開いたままで永久に返らない
    let Ok(stdout) = stdout_rx.recv_timeout(deadline.saturating_duration_since(Instant::now()))
    else {
        // 子は終わったが、パイプを継いだ孫が残っている。グループごと止める (読み取りのスレッドも終わる)
        kill_group(&mut child);
        return Err(format!(
            "{CONFIG_OVERRIDE_COMMAND_KEY} timed out ({}s) while reading its output: {command} \
             (a process it started may still be holding the pipe open)",
            timeout.as_secs()
        ));
    };
    // stderr だけを継いだ孫が残っていると、ここで締め切りを過ぎる。その時もグループごと止める
    // (stderr はエラーに載せるだけなので、読めなくても結果は stdout と終了コードで決める)
    let stderr = match stderr_rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
        Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(_) => {
            kill_group(&mut child);
            String::new()
        }
    };

    if !status.success() {
        return Err(format!(
            "{CONFIG_OVERRIDE_COMMAND_KEY} exited with an error (code={:?}): {command}\nstderr: {}",
            status.code(),
            truncate_chars(stderr.trim(), STDERR_MAX_CHARS)
        ));
    }
    // lossy に変換すると壊れたバイトが U+FFFD のまま YAML として通るので、読めない出力は受け取らない
    let stdout = String::from_utf8(stdout).map_err(|_| {
        format!("{CONFIG_OVERRIDE_COMMAND_KEY} produced output that is not valid UTF-8: {command}")
    })?;
    if stdout.trim().is_empty() {
        return Err(format!(
            "{CONFIG_OVERRIDE_COMMAND_KEY} produced no output: {command}"
        ));
    }
    Ok(stdout)
}

/// 子のプロセスグループ (= 子とその子孫) に SIGKILL を送る。グループのリーダー (子) が
/// 終わっていてもグループは残っているので、孫に届く。
fn kill_group(child: &mut std::process::Child) {
    #[cfg(unix)]
    unsafe {
        libc::killpg(child.id() as libc::pid_t, libc::SIGKILL);
    }
    let _ = child.kill();
}

fn read_all<R: Read>(pipe: &mut Option<R>) -> Vec<u8> {
    let mut buffer = Vec::new();
    if let Some(pipe) = pipe.as_mut() {
        let _ = pipe.read_to_end(&mut buffer);
    }
    buffer
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    match text.char_indices().nth(max_chars) {
        Some((index, _)) => format!("{}…", &text[..index]),
        None => text.to_string(),
    }
}

fn supplemented_path() -> String {
    supplement_path(&std::env::var("PATH").unwrap_or_default())
}

/// macOS の GUI アプリの PATH に Homebrew の定番パスを足す。Windows は区切りが `;` で、足すものも無い。
fn supplement_path(base: &str) -> String {
    let mut path = base.to_string();
    if cfg!(windows) {
        return path;
    }
    for extra in ["/opt/homebrew/bin", "/usr/local/bin"] {
        if base.split(':').any(|entry| entry == extra) {
            continue;
        }
        if !path.is_empty() {
            path.push(':');
        }
        path.push_str(extra);
    }
    path
}

#[cfg(test)]
mod tests {
    use super::*;

    fn yaml(text: &str) -> Mapping {
        parse_mapping(text, "test").unwrap()
    }

    #[test]
    fn merge_prefers_the_override_and_recurses_into_mappings() {
        let mut base = yaml("tabSummary:\n  enabled: true\n  model: a\ntargets: [{name: x}]\n");
        merge_mapping(
            &mut base,
            &yaml("tabSummary:\n  apiKey: k\n  model: b\ntargets: []\n"),
        );
        assert_eq!(
            base,
            yaml("tabSummary:\n  enabled: true\n  model: b\n  apiKey: k\ntargets: []\n")
        );
    }

    #[test]
    fn leaf_paths_skip_the_command_and_empty_mappings() {
        let keys = leaf_paths(&yaml(
            "config_override_command: x\ntabSummary:\n  apiKey: k\ntargets: []\nempty: {}\n",
        ));
        assert_eq!(keys, ["tabSummary.apiKey", "targets", "empty"]);
    }

    #[test]
    fn override_command_must_be_a_non_empty_string() {
        assert_eq!(override_command(&yaml("a: 1\n")).unwrap(), None);
        assert_eq!(
            override_command(&yaml("config_override_command: ' op read x '\n")).unwrap(),
            Some("op read x".to_string())
        );
        assert!(override_command(&yaml("config_override_command: ''\n")).is_err());
        assert!(override_command(&yaml("config_override_command: 3\n")).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn runs_without_a_shell_and_reports_failures() {
        let out =
            run_override_command("/usr/bin/printf 'a: $HOME|b'", Duration::from_secs(10)).unwrap();
        assert_eq!(out, "a: $HOME|b", "no shell expansion");
        let err = run_override_command(
            "/bin/sh -c 'echo oops >&2; exit 3'",
            Duration::from_secs(10),
        )
        .unwrap_err();
        assert!(
            err.contains("code=Some(3)") && err.contains("oops"),
            "{err}"
        );
        let err = run_override_command("/bin/sleep 5", Duration::from_millis(200)).unwrap_err();
        assert!(err.contains("timed out"), "{err}");
        // 子が先に終わり、パイプを継いだ孫が残る: 締め切りで孫ごと止めて返る
        let started = Instant::now();
        let err = run_override_command(
            "/bin/sh -c '(sleep 30; echo late) & echo early'",
            Duration::from_millis(500),
        )
        .unwrap_err();
        assert!(err.contains("while reading its output"), "{err}");
        assert!(started.elapsed() < Duration::from_secs(5));
        // stdout は閉じたが stderr を継いだ孫が残る: 締め切りで孫を止め、結果は stdout で決める
        let started = Instant::now();
        let out = run_override_command(
            "/bin/sh -c '(sleep 30 >/dev/null) & echo a: 1'",
            Duration::from_millis(500),
        )
        .unwrap();
        assert_eq!(out.trim(), "a: 1");
        assert!(started.elapsed() < Duration::from_secs(5));
        let err = run_override_command("/usr/bin/true", Duration::from_secs(10)).unwrap_err();
        assert!(err.contains("no output"), "{err}");
    }

    #[cfg(not(windows))]
    #[test]
    fn supplement_path_appends_missing_entries_only() {
        assert_eq!(
            supplement_path("/usr/bin:/opt/homebrew/bin"),
            "/usr/bin:/opt/homebrew/bin:/usr/local/bin"
        );
    }
}
