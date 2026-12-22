//! Settings 画面 (CYBERNEURA-DEV-1302) が `~/.config/beckwell/config.yaml` を読み書きする部分。
//!
//! 守っている規則 (CLAUDE.md の「Settings 画面」節も参照):
//!
//! - **読み書きするのはローカルの設定ファイルだけ。** `config_override_command` が
//!   マージする値 (1Password に置いた `tabSummary.apiKey` 等) は書き戻さない。保存はファイルを
//!   読み直し、ユーザーが変えた項目だけを差し替える。override が与えるキーは読み取り専用で、
//!   変更はここでも拒否する。
//! - **形式は YAML のまま。** 保存は構造からファイル全体を書き直すのでコメントが消える。
//!   初回の上書き前に元のテキストを `config.yaml.bak` に残し、コメントのあるファイルは
//!   ユーザーが一度確認してから書く (`SaveOutcome::NeedsCommentConfirmation`)。
//! - **読めない・パースできないファイルには書かない。** 保存する前に、変更後の設定全体を
//!   呼び出し側の検証 (Config へのデシリアライズと `target::build_targets`) に通す。
//!   書き込みは `CONFIG_WRITE_LOCK` で直列化し、一意な名前の一時ファイルに書き切って
//!   rename する。config.yaml が symlink ならリンク先 (多段でも最後) を書き換えてリンクを保つ。
//! - **秘密はフロントへ返さない。** `tabSummary.apiKey` は「設定されているか」だけを返す。
//!
//! 変えられるのは `EDITABLE_KEYS` のキーだけ (フロントからの任意のキーの書き込みを受けない)。
//! `targets` と `startupTab` は丸ごと差し替える。Tauri に依存しないので単体でテストできる。

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use serde_yaml::{Mapping, Value};

use crate::config_override::CONFIG_OVERRIDE_COMMAND_KEY;

static CONFIG_WRITE_LOCK: Mutex<()> = Mutex::new(());

/// Settings 画面から変えられるキー (ドット区切り)。
pub const EDITABLE_KEYS: [&str; 15] = [
    "startupCommand",
    "workingDirectory",
    "restoreTabs",
    "startupTab",
    "targets",
    "tabSummary.enabled",
    "tabSummary.provider",
    "tabSummary.display",
    "tabSummary.model",
    "tabSummary.command",
    "tabSummary.apiKey",
    "tabSummary.intervalSeconds",
    "panes.columnBreakpoints",
    "panes.rowBreakpoints",
    CONFIG_OVERRIDE_COMMAND_KEY,
];

/// 秘密の項目。値はフロントに返さない。
pub const SECRET_KEYS: [&str; 1] = ["tabSummary.apiKey"];

/// ローカルに `config_override_command` があるのにどのキーを上書きするか分からない時
/// (未読み込み・読み込み中・失敗) に、override 由来として扱うキー。コマンド以外を全部ロックする
/// (上書きされる値を「変えた」ように見せても効かないだけなので)。
pub const OVERRIDE_UNKNOWN_KEYS: [&str; 7] = [
    "startupCommand",
    "workingDirectory",
    "restoreTabs",
    "startupTab",
    "targets",
    "tabSummary",
    "panes",
];

fn lock_config_writes() -> std::sync::MutexGuard<'static, ()> {
    CONFIG_WRITE_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// 保存要求の 1 項目。`op` は `set` (値を書く) か `unset` (キーを消す = 既定値に戻す)。
#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct FieldChange {
    pub key: String,
    pub op: String,
    #[serde(default)]
    pub value: Option<serde_json::Value>,
}

/// Settings 画面からの保存要求。ユーザーが触った項目だけが入る。
#[derive(Debug, Default, Clone, Deserialize)]
pub struct SettingsPatch {
    #[serde(default)]
    pub changes: Vec<FieldChange>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct FieldMessage {
    pub field: String,
    pub message: String,
}

/// 保存の結果。
#[derive(Debug, Serialize, PartialEq)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum SaveOutcome {
    Saved {
        path: String,
        changed: bool,
        backup_created: Option<String>,
    },
    /// コメントのあるファイルで、保存するとコメントが消える。何も書いていない
    NeedsCommentConfirmation,
}

/// フォームに出すローカルの値 (JSON)。秘密の値は消し、`secretsSet` に名前だけ入れる。
#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LocalSettings {
    pub values: serde_json::Value,
    pub secrets_set: Vec<String>,
}

pub fn read_local_settings(doc: &Mapping) -> LocalSettings {
    let mut doc = doc.clone();
    let mut secrets_set = Vec::new();
    for key in SECRET_KEYS {
        let (parent, leaf) = split_key(key);
        let container = match parent {
            Some(parent) => match doc.get_mut(parent) {
                Some(Value::Mapping(map)) => map,
                _ => continue,
            },
            None => &mut doc,
        };
        if let Some(value) = container.remove(leaf) {
            if value.as_str().is_some_and(|s| !s.trim().is_empty()) {
                secrets_set.push(key.to_string());
            }
        }
    }
    let values = serde_json::to_value(Value::Mapping(doc)).unwrap_or(serde_json::Value::Null);
    LocalSettings {
        values,
        secrets_set,
    }
}

/// override の YAML が値を与えるキーのうち、Settings 画面の項目に関わるもの。
pub fn override_keys(overrides: &Mapping) -> Vec<String> {
    crate::config_override::leaf_paths(overrides)
}

fn split_key(key: &str) -> (Option<&str>, &str) {
    match key.split_once('.') {
        Some((parent, leaf)) => (Some(parent), leaf),
        None => (None, key),
    }
}

/// JSON の null を落とす (オブジェクトの中の未設定の項目を YAML に `null` として残さない)。
fn strip_nulls(value: serde_json::Value) -> serde_json::Value {
    match value {
        serde_json::Value::Object(map) => serde_json::Value::Object(
            map.into_iter()
                .filter(|(_, v)| !v.is_null())
                .map(|(k, v)| (k, strip_nulls(v)))
                .collect(),
        ),
        serde_json::Value::Array(items) => {
            serde_json::Value::Array(items.into_iter().map(strip_nulls).collect())
        }
        serde_json::Value::String(s) => serde_json::Value::String(s.trim().to_string()),
        other => other,
    }
}

/// 1 項目の値の形を確かめる (中身の妥当性は設定全体の検証が見る)。
fn check_value(key: &str, value: &serde_json::Value) -> Result<(), String> {
    match key {
        CONFIG_OVERRIDE_COMMAND_KEY => validate_command(value.as_str().unwrap_or("")),
        "tabSummary.apiKey" => {
            let text = value.as_str().unwrap_or("");
            if text.trim().is_empty() || text.trim().contains(char::is_whitespace) {
                return Err("Enter the API key without spaces, or remove it".into());
            }
            single_line("The API key", text)
        }
        "targets" if !value.is_array() => Err("targets must be a list".into()),
        "startupTab" if !value.is_object() => Err("startupTab must be a mapping".into()),
        "panes.columnBreakpoints" | "panes.rowBreakpoints" if !value.is_array() => Err(format!("{key} must be a list")),
        _ => Ok(()),
    }
}

/// `patch` を検証してローカル設定 `doc` に適用する。問題は全部まとめて返し、1 つでもあれば
/// `doc` は変えない。`validate` は変更後の設定全体を検証する (Config と build_targets)。
pub fn apply_patch(
    doc: &mut Mapping,
    patch: &SettingsPatch,
    override_keys: &[String],
    validate: impl Fn(&Mapping) -> Result<(), String>,
) -> Result<(), Vec<FieldMessage>> {
    let mut errors = Vec::new();
    let mut next = doc.clone();
    for change in &patch.changes {
        let key = change.key.as_str();
        let error = |message: String| FieldMessage {
            field: key.to_string(),
            message,
        };
        if !EDITABLE_KEYS.contains(&key) {
            errors.push(error(format!(
                "{key} cannot be changed from the Settings window"
            )));
            continue;
        }
        if is_overridden(override_keys, key) {
            errors.push(error(format!(
                "{key} is (or may be) provided by config_override_command (1Password etc.); change it there"
            )));
            continue;
        }
        let value = match change.op.as_str() {
            "unset" => None,
            "set" => match change.value.clone().map(strip_nulls) {
                Some(value) => {
                    if let Err(message) = check_value(key, &value) {
                        errors.push(error(message));
                        continue;
                    }
                    match serde_yaml::to_value(&value) {
                        Ok(value) => Some(value),
                        Err(e) => {
                            errors.push(error(e.to_string()));
                            continue;
                        }
                    }
                }
                None => {
                    errors.push(error("set needs a value".into()));
                    continue;
                }
            },
            other => {
                errors.push(error(format!("unknown op {other}")));
                continue;
            }
        };
        let (parent, leaf) = split_key(key);
        let container = match parent {
            None => &mut next,
            Some(parent) => {
                if !matches!(
                    next.get(parent),
                    None | Some(Value::Mapping(_)) | Some(Value::Null)
                ) {
                    errors.push(error(format!(
                        "{parent} in the file is not a mapping; fix it in a text editor"
                    )));
                    continue;
                }
                if !matches!(next.get(parent), Some(Value::Mapping(_))) {
                    if value.is_none() {
                        continue;
                    }
                    next.insert(Value::String(parent.into()), Value::Mapping(Mapping::new()));
                }
                match next.get_mut(parent) {
                    Some(Value::Mapping(map)) => map,
                    _ => unreachable!("inserted above"),
                }
            }
        };
        match value {
            None => {
                container.remove(leaf);
            }
            // 既存のキーはその場で差し替え (ファイルの並びを保つ)、無ければ末尾に足す
            Some(value) => match container.get_mut(leaf) {
                Some(slot) => *slot = value,
                None => {
                    container.insert(Value::String(leaf.into()), value);
                }
            },
        }
        if let Some(parent) = parent {
            if matches!(next.get(parent), Some(Value::Mapping(map)) if map.is_empty()) {
                next.remove(parent);
            }
        }
    }
    if errors.is_empty() {
        if let Err(message) = validate(&next) {
            errors.push(FieldMessage {
                field: String::new(),
                message,
            });
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    *doc = next;
    Ok(())
}

/// `field` の値が override から来るか: その項目自身か親が上書きされている、または子が
/// 上書きされている (`startupTab` や `targets` は丸ごと書き換えるので、子の 1 つでも override に
/// あれば触らせない)。
pub fn is_overridden(override_keys: &[String], field: &str) -> bool {
    override_keys.iter().any(|key| {
        key == field
            || field
                .strip_prefix(key.as_str())
                .is_some_and(|rest| rest.starts_with('.'))
            || key
                .strip_prefix(field)
                .is_some_and(|rest| rest.starts_with('.'))
    })
}

/// 構造から書き直すと消える YAML コメントがあるか。行頭か空白の後の `#` をコメントと
/// みなす。クォートは解釈しないので文字列中の `" #"` も数えるが、確認が 1 回増える
/// だけなので安全側。
pub fn has_comments(text: &str) -> bool {
    text.lines().any(|line| {
        line.trim_start().starts_with('#') || line.contains(" #") || line.contains("\t#")
    })
}

fn single_line(what: &str, value: &str) -> Result<(), String> {
    if value.contains(['\n', '\r', '\0']) {
        return Err(format!("{what} must be a single line"));
    }
    Ok(())
}

pub fn validate_command(value: &str) -> Result<(), String> {
    if value.trim().is_empty() {
        return Err("Enter a command, or reset it to remove the override".into());
    }
    single_line("The command", value)?;
    match shlex::split(value) {
        Some(parts) if !parts.is_empty() => Ok(()),
        _ => Err("The command has an unclosed quote".into()),
    }
}

/// `path` が symlink (dotfiles 管理の設定) でも、リンク先を書き換えてリンクを保つため
/// の書き込み先。リンク切れでもリンク先に作る。
pub fn resolve_write_target(path: &Path) -> Result<PathBuf, String> {
    if let Ok(real) = std::fs::canonicalize(path) {
        return Ok(crate::target::plain_path(real));
    }
    // リンク切れ。最後のリンク先まで辿る (1 段だけだと、多段のリンクの途中のリンクを
    // rename で普通のファイルに置き換えてしまう)。循環は段数の上限で止める
    let mut target = path.to_path_buf();
    let mut hops = 0;
    while let Ok(link) = std::fs::read_link(&target) {
        hops += 1;
        if hops > 40 {
            return Err(format!(
                "Too many levels of symbolic links: {}",
                path.display()
            ));
        }
        target = if link.is_absolute() {
            link
        } else {
            target.parent().map(|p| p.join(&link)).unwrap_or(link)
        };
    }
    if let Some(dir) = target.parent() {
        std::fs::create_dir_all(dir)
            .map_err(|e| format!("Failed to create {}: {}", dir.display(), e))?;
    }
    Ok(target)
}

/// `target` と同じディレクトリに、まだ存在しない一時ファイルの名前を作る。
/// 固定名にすると、そこに置かれた symlink を辿って別のファイル (設定本体を含む) を
/// 切り詰めうるので、プロセス ID と時刻と連番で一意にし、`create_new` で開く。
fn unique_temp_path(target: &Path) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let name = target
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "config.yaml".into());
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    target.with_file_name(format!(
        ".{name}.{}-{nanos}-{}.tmp",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ))
}

/// 中身を一時ファイルに書き切ってから rename する。パーミッションは常に 600
/// (API キーが平文で入りうるため)。一時ファイルは `create_new` (O_EXCL) で作る。
fn write_file_atomically(target: &Path, content: &str) -> Result<(), String> {
    let temp = unique_temp_path(target);
    let result = (|| -> std::io::Result<()> {
        use std::io::Write;
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&temp)?;
        // mode は umask で更に絞られるだけだが、所有者ビットが落ちる異常な umask に備える
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
        }
        file.write_all(content.as_bytes())?;
        file.sync_all()?;
        std::fs::rename(&temp, target)
    })();
    if let Err(e) = result {
        let _ = std::fs::remove_file(&temp);
        return Err(format!("Failed to write {}: {}", target.display(), e));
    }
    Ok(())
}

/// Settings 画面が最初に上書きする前のファイルを残すバックアップのパス。
pub fn backup_path_for(target: &Path) -> PathBuf {
    let name = target
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "config.yaml".into());
    target.with_file_name(format!("{name}.bak"))
}

/// バックアップが無ければ作る。既にあれば触らない (最初の保存より前の状態こそ残す価値がある)。
/// 書き切ってから rename するので、失敗で途中までの `.bak` が残ることはない。
fn write_backup_once(target: &Path, original: &str) -> Result<Option<PathBuf>, String> {
    let backup = backup_path_for(target);
    if std::fs::symlink_metadata(&backup).is_ok() {
        return Ok(None);
    }
    write_file_atomically(&backup, original)?;
    Ok(Some(backup))
}

/// ローカル設定のテキストをパースする。マッピングでなければエラー (呼び出し側は書かない)。
pub fn parse_local(text: &str) -> Result<Mapping, String> {
    let value: Value = serde_yaml::from_str(text).map_err(|e| {
        format!(
            "config.yaml could not be parsed, so the Settings window will not save over it. Fix it in a text editor first: {e}"
        )
    })?;
    match value {
        Value::Mapping(map) => Ok(map),
        // コメントだけ・空のファイルは null になる
        Value::Null => Ok(Mapping::new()),
        _ => Err(
            "config.yaml is not a YAML mapping, so the Settings window will not save over it"
                .into(),
        ),
    }
}

/// `path` の設定ファイルへ `patch` を保存する。ファイルが無ければ空の設定から作る。
/// ロックの中でファイルを読み直すので、今のディスクの内容に変更を当て、触ったキーだけが変わる。
pub fn save_patch(
    path: &Path,
    patch: &SettingsPatch,
    override_keys: &[String],
    allow_drop_comments: bool,
    validate: impl Fn(&Mapping) -> Result<(), String>,
) -> Result<SaveOutcome, String> {
    let _guard = lock_config_writes();
    let original = match std::fs::read_to_string(path) {
        Ok(text) => Some(text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(format!("Failed to read {}: {}", path.display(), e)),
    };
    let mut doc = parse_local(original.as_deref().unwrap_or(""))?;
    let before = doc.clone();
    apply_patch(&mut doc, patch, override_keys, validate).map_err(|errors| {
        errors
            .iter()
            .map(|e| {
                if e.field.is_empty() {
                    e.message.clone()
                } else {
                    format!("{}: {}", e.field, e.message)
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
    })?;
    if doc == before {
        return Ok(SaveOutcome::Saved {
            path: path.display().to_string(),
            changed: false,
            backup_created: None,
        });
    }
    if original.as_deref().is_some_and(has_comments) && !allow_drop_comments {
        return Ok(SaveOutcome::NeedsCommentConfirmation);
    }
    let text = serde_yaml::to_string(&Value::Mapping(doc.clone()))
        .map_err(|e| format!("Failed to write the settings as YAML: {e}"))?;
    if parse_local(&text)? != doc {
        return Err("The settings did not survive a YAML round trip, so nothing was saved".into());
    }
    let target = resolve_write_target(path)?;
    let backup = match &original {
        Some(original) => write_backup_once(&target, original)?,
        None => None,
    };
    write_file_atomically(&target, &text)?;
    Ok(SaveOutcome::Saved {
        path: target.display().to_string(),
        changed: true,
        backup_created: backup.map(|p| p.display().to_string()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn yaml(text: &str) -> Mapping {
        parse_local(text).unwrap()
    }

    fn change(key: &str, value: serde_json::Value) -> FieldChange {
        FieldChange {
            key: key.into(),
            op: "set".into(),
            value: Some(value),
        }
    }

    fn unset(key: &str) -> FieldChange {
        FieldChange {
            key: key.into(),
            op: "unset".into(),
            value: None,
        }
    }

    fn patch(changes: Vec<FieldChange>) -> SettingsPatch {
        SettingsPatch { changes }
    }

    fn ok(_: &Mapping) -> Result<(), String> {
        Ok(())
    }

    fn temp_config(name: &str, content: Option<&str>) -> (PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!(
            "beckwell-settings-test-{}-{}",
            std::process::id(),
            name
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.yaml");
        if let Some(content) = content {
            std::fs::write(&path, content).unwrap();
        }
        (dir, path)
    }

    #[test]
    fn reads_local_values_without_the_api_key() {
        let local = read_local_settings(&yaml(
            "tabSummary:\n  enabled: true\n  apiKey: sk-secret\nrestoreTabs: false\n",
        ));
        assert_eq!(local.secrets_set, ["tabSummary.apiKey"]);
        assert_eq!(local.values["tabSummary"]["enabled"], true);
        assert!(!serde_json::to_string(&local).unwrap().contains("sk-secret"));
    }

    #[test]
    fn patch_sets_nested_keys_and_removes_empty_parents() {
        let mut doc = yaml("startupCommand: ls\ntabSummary:\n  enabled: true\n");
        let p = patch(vec![
            change("tabSummary.model", serde_json::json!(" gpt-x ")),
            unset("tabSummary.enabled"),
            change("restoreTabs", serde_json::json!(false)),
            change(
                "targets",
                serde_json::json!([{ "name": "a", "ssh": "u@h", "avatar": null }]),
            ),
        ]);
        apply_patch(&mut doc, &p, &[], ok).unwrap();
        assert_eq!(
            serde_yaml::to_string(&doc).unwrap(),
            "startupCommand: ls\ntabSummary:\n  model: gpt-x\nrestoreTabs: false\ntargets:\n- name: a\n  ssh: u@h\n"
        );
        let p = patch(vec![unset("tabSummary.model")]);
        apply_patch(&mut doc, &p, &[], ok).unwrap();
        assert!(
            doc.get("tabSummary").is_none(),
            "an emptied mapping is removed"
        );
    }

    #[test]
    fn patch_rejects_unknown_overridden_and_invalid_changes() {
        let mut doc = yaml("startupCommand: ls\n");
        let before = doc.clone();
        let p = patch(vec![
            change("somethingElse", serde_json::json!(1)),
            change("tabSummary.apiKey", serde_json::json!("sk-1")),
            change("config_override_command", serde_json::json!("op read \"x")),
            change("targets", serde_json::json!({})),
        ]);
        let errors = apply_patch(&mut doc, &p, &["tabSummary.apiKey".into()], ok).unwrap_err();
        let fields: Vec<_> = errors.iter().map(|e| e.field.as_str()).collect();
        assert_eq!(
            fields,
            [
                "somethingElse",
                "tabSummary.apiKey",
                "config_override_command",
                "targets"
            ]
        );
        assert_eq!(doc, before);
    }

    #[test]
    fn whole_config_validation_runs_before_anything_is_applied() {
        let mut doc = yaml("startupCommand: ls\n");
        let p = patch(vec![change("restoreTabs", serde_json::json!(true))]);
        let errors = apply_patch(&mut doc, &p, &[], |_| Err("bad targets".into())).unwrap_err();
        assert_eq!(errors[0].message, "bad targets");
        assert_eq!(doc, yaml("startupCommand: ls\n"));
    }

    #[test]
    fn unknown_override_locks_everything_but_the_command() {
        let keys: Vec<String> = OVERRIDE_UNKNOWN_KEYS
            .iter()
            .map(|k| k.to_string())
            .collect();
        let mut doc = yaml("config_override_command: op read x\n");
        let p = patch(vec![change("tabSummary.model", serde_json::json!("m"))]);
        assert!(apply_patch(&mut doc, &p, &keys, ok).is_err());
        let p = patch(vec![change(
            "config_override_command",
            serde_json::json!("op read y"),
        )]);
        apply_patch(&mut doc, &p, &keys, ok).unwrap();
    }

    #[test]
    fn a_child_override_locks_the_whole_value() {
        let keys = override_keys(&yaml("startupTab:\n  agent: codex\n"));
        assert!(is_overridden(&keys, "startupTab"));
        assert!(!is_overridden(&keys, "startupCommand"));
        let mut doc = yaml("startupTab: {target: local, mode: chat, agent: claude}\n");
        let p = patch(vec![unset("startupTab")]);
        assert!(apply_patch(&mut doc, &p, &keys, ok).is_err());
    }

    #[test]
    fn patch_deserializes_from_the_frontend_shape() {
        let p: SettingsPatch = serde_json::from_str(
            r#"{"changes":[{"key":"restoreTabs","op":"set","value":false},{"key":"tabSummary.apiKey","op":"unset"}]}"#,
        )
        .unwrap();
        assert_eq!(p.changes.len(), 2);
        assert_eq!(p.changes[1].value, None);
    }

    #[test]
    fn save_round_trips_keeps_a_backup_once_and_asks_about_comments() {
        let original = "# notes\nstartupCommand: ls\n";
        let (dir, path) = temp_config("roundtrip", Some(original));
        let p = patch(vec![change("workingDirectory", serde_json::json!("~/w"))]);
        assert_eq!(
            save_patch(&path, &p, &[], false, ok).unwrap(),
            SaveOutcome::NeedsCommentConfirmation
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
        let SaveOutcome::Saved { backup_created, .. } =
            save_patch(&path, &p, &[], true, ok).unwrap()
        else {
            panic!("expected a save");
        };
        let backup = PathBuf::from(backup_created.unwrap());
        assert_eq!(std::fs::read_to_string(&backup).unwrap(), original);
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "startupCommand: ls\nworkingDirectory: ~/w\n"
        );
        let p = patch(vec![change("workingDirectory", serde_json::json!("~/x"))]);
        assert!(matches!(
            save_patch(&path, &p, &[], false, ok).unwrap(),
            SaveOutcome::Saved {
                backup_created: None,
                ..
            }
        ));
        assert_eq!(std::fs::read_to_string(&backup).unwrap(), original);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn save_refuses_a_broken_file_and_never_writes_override_values() {
        let (dir, path) = temp_config("broken", Some("targets: [\n"));
        let p = patch(vec![change("restoreTabs", serde_json::json!(true))]);
        assert!(save_patch(&path, &p, &[], true, ok).is_err());
        assert!(!backup_path_for(&path).exists());
        std::fs::write(&path, "restoreTabs: true\n").unwrap();
        let keys = override_keys(&yaml("tabSummary:\n  apiKey: sk-from-1password\n"));
        let p = patch(vec![change("restoreTabs", serde_json::json!(false))]);
        save_patch(&path, &p, &keys, false, ok).unwrap();
        assert!(!std::fs::read_to_string(&path).unwrap().contains("apiKey"));
        let p = patch(vec![change(
            "tabSummary.apiKey",
            serde_json::json!("sk-local"),
        )]);
        assert!(save_patch(&path, &p, &keys, false, ok).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_missing_file_is_created_without_a_backup() {
        let (dir, path) = temp_config("missing", None);
        let p = patch(vec![change("restoreTabs", serde_json::json!(false))]);
        assert!(matches!(
            save_patch(&path, &p, &[], false, ok).unwrap(),
            SaveOutcome::Saved {
                changed: true,
                backup_created: None,
                ..
            }
        ));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_are_kept_and_planted_links_are_not_followed() {
        use std::os::unix::fs::PermissionsExt;
        let (dir, _) = temp_config("symlink", None);
        let real_dir = dir.join("dotfiles");
        std::fs::create_dir_all(&real_dir).unwrap();
        let real = real_dir.join("beckwell.yaml");
        std::fs::write(&real, "restoreTabs: true\n").unwrap();
        let link = dir.join("link.yaml");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let victim = dir.join("victim.txt");
        std::fs::write(&victim, "keep me\n").unwrap();
        std::os::unix::fs::symlink(&victim, real_dir.join("beckwell.yaml.tmp")).unwrap();
        let p = patch(vec![change("restoreTabs", serde_json::json!(false))]);
        save_patch(&link, &p, &[], false, ok).unwrap();
        assert!(std::fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink());
        assert_eq!(
            std::fs::read_to_string(&real).unwrap(),
            "restoreTabs: false\n"
        );
        assert_eq!(std::fs::read_to_string(&victim).unwrap(), "keep me\n");
        let mode = std::fs::metadata(&real).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_dangling_symlink_chain_is_followed_to_the_end() {
        let (dir, _) = temp_config("chain", None);
        let first = dir.join("first.yml");
        let alias = dir.join("alias.yml");
        let real = dir.join("sub").join("real.yml");
        std::os::unix::fs::symlink(&alias, &first).unwrap();
        std::os::unix::fs::symlink(&real, &alias).unwrap();
        assert_eq!(resolve_write_target(&first).unwrap(), real);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
