//! `config_override_command` (CYBERNEURA-DEV-1302).
//!
//! Writing `config_override_command: <command>` at the top level of config.yaml runs that command
//! and recursively merges the YAML on its stdout into config.yaml (the fetched side wins; mappings
//! are merged by going inside, anything else is replaced whole). It is a way to keep API keys
//! (`tabSummary.apiKey`) and the like in 1Password without writing them in plain text in
//! config.yaml, and it behaves the same as Astragal / QuickLLM:
//!
//! - No shell in between (split into argv with shlex; no pipes, redirects or variable expansion)
//! - Times out after 60 seconds and leaves no child processes behind
//! - Adds Homebrew's usual paths to the minimal PATH of a GUI launch
//! - Even if the fetched YAML contains `config_override_command`, it is not fetched recursively
//!
//! 1Password takes a few seconds and also asks for Touch ID, so the result is cached. It is re-read
//! when the modification time of the local config.yaml changes or when saving in the Settings
//! screen (`invalidate`). Failures are cached for only 60 seconds (so dialogs don't come up back to
//! back). When the fetch fails it runs with the local settings only (the error is shown in the
//! Settings screen through `last_error`).

use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

use serde_yaml::{Mapping, Value};

pub const CONFIG_OVERRIDE_COMMAND_KEY: &str = "config_override_command";

const OVERRIDE_COMMAND_TIMEOUT: Duration = Duration::from_secs(60);

/// How long a failure stays cached
const FAILURE_RETRY_INTERVAL: Duration = Duration::from_secs(60);

/// The limit (in characters) of stderr included in an error
const STDERR_MAX_CHARS: usize = 500;

/// The fetched YAML. The keys it gives values to are found with `leaf_paths(&overrides)`.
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

/// The cache generation. Advanced when saving in the Settings screen. The cache lock is held for
/// the whole time the command runs, so with an approach that takes the lock and drops it, saving
/// wouldn't return while the command waits for authentication. A generation can invalidate without
/// waiting.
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

/// Runs `command` (if the cache is stale) and returns the fetched YAML. `path` is the local
/// config.yaml (to invalidate the cache by modification time).
pub fn fetch(command: &str, path: &Path) -> Result<Fetched, String> {
    fetch_with(command, path, false)
}

/// For Load / Retry in the Settings screen. Runs again without using a cached failure (60 seconds)
/// (so it can be retried right after unlocking 1Password). A cached success is used as is.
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
    // Note it before running (if a save happens while running, this result is not used from then
    // on)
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

/// Looks only at the current cache, without running or waiting for the command. None = not loaded
/// yet / loading / stale.
pub fn cached(command: &str, path: &Path) -> Option<Result<Fetched, String>> {
    let cache = CACHE.try_lock().ok()?;
    cache
        .as_ref()
        .filter(|entry| entry_is_fresh(entry, command, path))
        .map(|entry| entry.result.clone())
}

/// The top-level `config_override_command` (None if not set). An error if the key exists but is not
/// a string or is empty (silently ignoring it would hide that it's running on the local settings
/// without the override taking effect).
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
        // All-comment / empty is treated as "nothing"
        Value::Null => Ok(Mapping::new()),
        Value::Mapping(mapping) => Ok(mapping),
        _ => Err(format!("{source} is not a YAML mapping")),
    }
}

/// Recursively merges the fetched YAML (over) into the local settings (base). The over side wins.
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

/// Lists the leaf keys of a mapping, dot-separated. `config_override_command` is not counted.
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

/// Runs the command without a shell and returns stdout. Errors include the command and stderr but
/// not stdout (usually secret).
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
        // A GUI launched from Finder / Dock has a minimal PATH, and Homebrew's op and the like
        // aren't found
        .env("PATH", supplemented_path())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // Start it in its own process group, so that on timeout the grandchildren the command started
    // are stopped together (stopping only the child leaves grandchildren that inherited the pipe,
    // and the reading thread doesn't end either)
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed to run {CONFIG_OVERRIDE_COMMAND_KEY}: {command}: {e}"))?;

    // Start reading before waiting, so the child doesn't block on a full pipe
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
                    // Leaving a child hung waiting for authentication would add one on every load.
                    // Stop the grandchildren too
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

    // Wait for reading to finish within the deadline too. If the child exits first leaving a
    // grandchild that inherited stdout, the pipe stays open and it never returns
    let Ok(stdout) = stdout_rx.recv_timeout(deadline.saturating_duration_since(Instant::now()))
    else {
        // The child ended, but a grandchild that inherited the pipe remains. Stop the whole group
        // (the reading thread ends too)
        kill_group(&mut child);
        return Err(format!(
            "{CONFIG_OVERRIDE_COMMAND_KEY} timed out ({}s) while reading its output: {command} \
             (a process it started may still be holding the pipe open)",
            timeout.as_secs()
        ));
    };
    // If a grandchild that inherited only stderr remains, the deadline passes here. Stop the whole
    // group in that case too (stderr only goes into the error, so even if it can't be read the
    // result is decided by stdout and the exit code)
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
    // Converting lossily would let broken bytes pass as YAML as U+FFFD, so unreadable output is not
    // accepted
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

/// Sends SIGKILL to the child's process group (= the child and its descendants). The group remains
/// even if its leader (the child) has ended, so it reaches the grandchildren.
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

/// Adds Homebrew's usual paths to the PATH of a macOS GUI app. On Windows the separator is `;` and
/// there is nothing to add.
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
        // The child ends first and a grandchild that inherited the pipe remains: at the deadline,
        // stop it along with the grandchild and return
        let started = Instant::now();
        let err = run_override_command(
            "/bin/sh -c '(sleep 30; echo late) & echo early'",
            Duration::from_millis(500),
        )
        .unwrap_err();
        assert!(err.contains("while reading its output"), "{err}");
        assert!(started.elapsed() < Duration::from_secs(5));
        // stdout closed but a grandchild that inherited stderr remains: at the deadline, stop the
        // grandchild; the result is decided by stdout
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
