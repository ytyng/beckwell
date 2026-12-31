//! Projects: a folder of records per piece of work (`projects` in config.yaml). A project chat tab
//! runs in the projects root, and the app's tools (src/lib/projects/) call the commands here.
//!
//! ```text
//! <root>/AGENTS.md, CLAUDE.md          how the folder is laid out, for sessions opened outside Beckwell
//! <root>/<YYYYMMDD>-<topic>/beckwell.json   the app's record (sessions). Written only by the app
//! <root>/<YYYYMMDD>-<topic>/PROJECT.md      the summary of the conversation, given by the agent
//! ```
//!
//! The summary is not named AGENTS.md: Codex loads that as instructions, so text collected during
//! the work would turn into instructions.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

const RECORD_FILE: &str = "beckwell.json";
const SUMMARY_FILE: &str = "PROJECT.md";
const DEFAULT_ROOT: &str = "~/beckwell-projects";
const TOPIC_MAX_CHARS: usize = 40;
const TITLE_MAX_CHARS: usize = 200;
const SUMMARY_MAX_BYTES: usize = 256 * 1024;
const SEARCH_LIMIT: usize = 10;
const SNIPPET_CHARS: usize = 240;

const ROOT_AGENTS_MD: &str = include_str!("projects_agents.md");
const ROOT_CLAUDE_MD: &str = "@AGENTS.md\n";

// Read, change and write back beckwell.json one at a time (several tabs can use the same project)
static WRITE_LOCK: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", try_from = "RawProjects")]
pub struct ProjectsConfig {
    /// The projects root. `~/beckwell-projects` when omitted
    pub dir: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RawProjects {
    dir: Option<String>,
}

impl TryFrom<RawProjects> for ProjectsConfig {
    type Error = String;

    fn try_from(raw: RawProjects) -> Result<Self, Self::Error> {
        let dir = raw.dir.filter(|dir| !dir.trim().is_empty());
        if let Some(dir) = &dir {
            // A relative path would depend on where the app was started
            if !Path::new(&crate::target::expand_home(dir)).is_absolute() {
                return Err("projects.dir: use an absolute path or one starting with ~/".into());
            }
        }
        Ok(Self { dir })
    }
}

impl ProjectsConfig {
    fn root(&self) -> PathBuf {
        PathBuf::from(crate::target::expand_home(self.dir.as_deref().unwrap_or(DEFAULT_ROOT)))
    }
}

/// The main session a project was worked on in.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionRef {
    pub agent: String,
    pub session_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SessionRecord {
    agent: String,
    session_id: String,
    started_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProjectRecord {
    version: u32,
    app: String,
    machine: String,
    title: String,
    status: String,
    started_at: String,
    updated_at: String,
    #[serde(default)]
    sessions: Vec<SessionRecord>,
    // Tells whether PROJECT.md was edited by someone else since the app wrote it
    #[serde(default, skip_serializing_if = "Option::is_none")]
    summary_hash: Option<String>,
    // Fields written by a newer version are kept
    #[serde(flatten)]
    extra: serde_json::Map<String, serde_json::Value>,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ProjectInfo {
    project: String,
    path: String,
    title: String,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ProjectMatch {
    project: String,
    path: String,
    title: String,
    status: String,
    machine: String,
    started_at: String,
    updated_at: String,
    sessions: Vec<SessionRef>,
    snippet: String,
}

fn describe(action: &str, path: &Path, error: impl std::fmt::Display) -> String {
    format!("Failed to {action} {}: {error}", path.display())
}

/// The name of this machine, as it appears in the records.
pub fn machine_name() -> String {
    #[cfg(unix)]
    let name = {
        let mut buffer = [0u8; 256];
        // One byte is kept so that the name always ends with a NUL
        let result = unsafe { libc::gethostname(buffer.as_mut_ptr().cast(), buffer.len() - 1) };
        let end = buffer.iter().position(|b| *b == 0).unwrap_or(0);
        if result == 0 { String::from_utf8_lossy(&buffer[..end]).into_owned() } else { String::new() }
    };
    #[cfg(not(unix))]
    let name = std::env::var("COMPUTERNAME").unwrap_or_default();
    let name = name.strip_suffix(".local").unwrap_or(&name).trim();
    if name.is_empty() { "unknown".into() } else { name.into() }
}

// FNV-1a. It only detects edits, and unlike std's hasher the value is the same in every build
fn content_hash(text: &str) -> String {
    let hash = text.bytes().fold(0xcbf2_9ce4_8422_2325u64, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3));
    format!("{hash:016x}")
}

fn one_line(text: &str, max: usize) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ").chars().filter(|c| !c.is_control()).take(max).collect()
}

// The topic as a folder name: letters and digits of any language, joined with "-"
fn topic_slug(topic: &str) -> String {
    let mut slug = String::new();
    for c in topic.to_lowercase().chars() {
        if slug.chars().count() >= TOPIC_MAX_CHARS {
            break;
        }
        if c.is_alphanumeric() {
            slug.push(c);
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let slug = slug.trim_end_matches('-');
    if slug.is_empty() { "project".into() } else { slug.into() }
}

fn is_date(text: &str) -> bool {
    text.len() == 8 && text.bytes().all(|b| b.is_ascii_digit())
}

// The names come from an agent, so only a folder directly under the root with the app's record in it
// is accepted (a symlink could lead anywhere)
fn project_dir(root: &Path, project: &str) -> Result<PathBuf, String> {
    let unknown = || format!("Unknown project: {project}. Use the project name returned by create_project or search_projects");
    let valid = project.split_once('-').is_some_and(|(date, topic)| is_date(date) && !topic.is_empty())
        && !project.contains(['/', '\\', ':', '\0']);
    if !valid {
        return Err(unknown());
    }
    let path = root.join(project);
    let is_directory = std::fs::symlink_metadata(&path).is_ok_and(|meta| meta.is_dir());
    if !is_directory || !path.join(RECORD_FILE).is_file() {
        return Err(unknown());
    }
    Ok(path)
}

fn read_record(directory: &Path) -> Result<ProjectRecord, String> {
    let path = directory.join(RECORD_FILE);
    let text = std::fs::read_to_string(&path).map_err(|e| describe("read", &path, e))?;
    serde_json::from_str(&text).map_err(|e| describe("parse", &path, e))
}

fn write_record(directory: &Path, record: &ProjectRecord) -> Result<(), String> {
    let text = serde_json::to_string_pretty(record).map_err(|e| e.to_string())?;
    crate::tab_state::save_to(&directory.join(RECORD_FILE), &format!("{text}\n"))
}

fn add_session(record: &mut ProjectRecord, session: Option<SessionRef>, now: &str) {
    let Some(session) = session else { return };
    if record.sessions.iter().any(|s| s.session_id == session.session_id) {
        return;
    }
    record.sessions.push(SessionRecord { agent: session.agent, session_id: session.session_id, started_at: now.into() });
}

// Creates the file only if nothing is there, so a file the user edited is never overwritten
fn write_if_missing(path: &Path, text: &str) -> Result<(), String> {
    use std::io::Write;
    match std::fs::OpenOptions::new().write(true).create_new(true).open(path) {
        Ok(mut file) => file.write_all(text.as_bytes()).map_err(|e| describe("write", path, e)),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        Err(e) => Err(describe("create", path, e)),
    }
}

fn prepare(root: &Path) -> Result<(), String> {
    std::fs::create_dir_all(root).map_err(|e| describe("create", root, e))?;
    write_if_missing(&root.join("AGENTS.md"), ROOT_AGENTS_MD)?;
    write_if_missing(&root.join("CLAUDE.md"), ROOT_CLAUDE_MD)
}

fn summary_text(title: &str, summary: &str) -> String {
    let summary = summary.trim();
    if summary.starts_with("# ") {
        format!("{summary}\n")
    } else {
        format!("# {title}\n\n{summary}\n")
    }
}

/// `now` is the local time with its offset (ISO 8601), given by the frontend.
fn create(root: &Path, topic: &str, title: &str, session: Option<SessionRef>, now: &str) -> Result<ProjectInfo, String> {
    let title = one_line(title, TITLE_MAX_CHARS);
    if title.is_empty() {
        return Err("The title is empty".into());
    }
    let date: String = now.chars().take(10).filter(|c| *c != '-').collect();
    if !is_date(&date) {
        return Err(format!("Invalid time: {now}"));
    }
    prepare(root)?;
    let _lock = WRITE_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let base = format!("{date}-{}", topic_slug(topic));
    let mut project = base.clone();
    let mut serial = 1;
    let directory = loop {
        let directory = root.join(&project);
        // create_dir fails on an existing folder, so two tabs never share one by accident
        match std::fs::create_dir(&directory) {
            Ok(()) => break directory,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && serial < 100 => {
                serial += 1;
                project = format!("{base}-{serial}");
            }
            Err(e) => return Err(describe("create", &directory, e)),
        }
    };
    let text = summary_text(&title, "(No summary yet)");
    let mut record = ProjectRecord {
        version: 1,
        app: "Beckwell".into(),
        machine: machine_name(),
        title: title.clone(),
        status: "active".into(),
        started_at: now.into(),
        updated_at: now.into(),
        sessions: Vec::new(),
        summary_hash: Some(content_hash(&text)),
        extra: Default::default(),
    };
    add_session(&mut record, session, now);
    crate::tab_state::save_to(&directory.join(SUMMARY_FILE), &text)?;
    write_record(&directory, &record)?;
    Ok(ProjectInfo { project, path: directory.to_string_lossy().into_owned(), title })
}

fn update_summary(root: &Path, project: &str, update: SummaryUpdate, session: Option<SessionRef>, now: &str) -> Result<ProjectInfo, String> {
    if update.summary.trim().is_empty() {
        return Err("The summary is empty".into());
    }
    if update.summary.len() > SUMMARY_MAX_BYTES {
        return Err(format!("The summary is too long (up to {} KB)", SUMMARY_MAX_BYTES / 1024));
    }
    if update.status.as_deref().is_some_and(|status| status != "active" && status != "done") {
        return Err("status must be \"active\" or \"done\"".into());
    }
    let _lock = WRITE_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let directory = project_dir(root, project)?;
    let mut record = read_record(&directory)?;
    let path = directory.join(SUMMARY_FILE);
    let current = match std::fs::read_to_string(&path) {
        Ok(text) => Some(text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(describe("read", &path, e)),
    };
    let edited = current.as_deref().is_some_and(|text| record.summary_hash.as_deref() != Some(content_hash(text).as_str()));
    if edited && !update.replace_edited {
        return Err(format!(
            "{} was edited outside of this tool, so it was not replaced. Read it, carry the edits over into the summary, and call again with replace_edited: true",
            path.display()
        ));
    }
    let text = summary_text(&record.title, &update.summary);
    crate::tab_state::save_to(&path, &text)?;
    record.summary_hash = Some(content_hash(&text));
    if let Some(status) = update.status {
        record.status = status;
    }
    record.updated_at = now.into();
    add_session(&mut record, session, now);
    write_record(&directory, &record)?;
    Ok(ProjectInfo { project: project.into(), path: directory.to_string_lossy().into_owned(), title: record.title })
}

// The part of the summary around the first matching word
fn snippet(text: &str, words: &[String]) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let chars: Vec<char> = flat.chars().collect();
    // Lowercasing can change the length, so it is done per character, keeping the positions
    let lower: Vec<char> = chars.iter().map(|c| c.to_lowercase().next().unwrap_or(*c)).collect();
    let position = words
        .iter()
        .filter_map(|word| {
            let word: Vec<char> = word.chars().collect();
            lower.windows(word.len()).position(|part| part == word)
        })
        .min()
        .unwrap_or(0);
    let start = position.saturating_sub(SNIPPET_CHARS / 4);
    chars.iter().skip(start).take(SNIPPET_CHARS).collect()
}

/// The projects containing the most of the words in `query`, newest first among equals. An empty
/// query lists the latest ones.
fn search(root: &Path, query: &str) -> Result<Vec<ProjectMatch>, String> {
    let words: Vec<String> = query.to_lowercase().split_whitespace().map(String::from).collect();
    let entries = match std::fs::read_dir(root) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(describe("read", root, e)),
    };
    let mut found = Vec::new();
    for entry in entries.flatten() {
        let project = entry.file_name().to_string_lossy().into_owned();
        // One broken record must not hide the others
        let Ok(directory) = project_dir(root, &project) else { continue };
        let Ok(record) = read_record(&directory) else { continue };
        let summary = std::fs::read_to_string(directory.join(SUMMARY_FILE)).unwrap_or_default();
        let text = format!("{project}\n{}\n{summary}", record.title).to_lowercase();
        let score = words.iter().filter(|word| text.contains(word.as_str())).count();
        if score == 0 && !words.is_empty() {
            continue;
        }
        let item = ProjectMatch {
            path: directory.to_string_lossy().into_owned(),
            project,
            title: record.title,
            status: record.status,
            machine: record.machine,
            started_at: record.started_at,
            updated_at: record.updated_at,
            sessions: record.sessions.into_iter().map(|s| SessionRef { agent: s.agent, session_id: s.session_id }).collect(),
            snippet: snippet(&summary, &words),
        };
        found.push((score, item));
    }
    found.sort_by(|(a_score, a), (b_score, b)| b_score.cmp(a_score).then_with(|| b.updated_at.cmp(&a.updated_at)).then_with(|| b.project.cmp(&a.project)));
    Ok(found.into_iter().take(SEARCH_LIMIT).map(|(_, item)| item).collect())
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SummaryUpdate {
    summary: String,
    status: Option<String>,
    #[serde(default)]
    replace_edited: bool,
}

async fn with_root<T: Send + 'static>(task: impl FnOnce(&Path) -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(move || task(&crate::load_config()?.projects.root()))
        .await
        .map_err(|e| e.to_string())?
}

/// Creates the projects root if needed and returns it (the working directory of a project tab).
#[tauri::command]
pub async fn projects_prepare() -> Result<String, String> {
    with_root(|root| {
        prepare(root)?;
        Ok(root.to_string_lossy().into_owned())
    })
    .await
}

#[tauri::command]
pub async fn project_create(topic: String, title: String, session: Option<SessionRef>, now: String) -> Result<ProjectInfo, String> {
    with_root(move |root| create(root, &topic, &title, session, &now)).await
}

#[tauri::command]
pub async fn project_update_summary(project: String, update: SummaryUpdate, session: Option<SessionRef>, now: String) -> Result<ProjectInfo, String> {
    with_root(move |root| update_summary(root, &project, update, session, &now)).await
}

#[tauri::command]
pub async fn project_search(query: String) -> Result<Vec<ProjectMatch>, String> {
    with_root(move |root| search(root, &query)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: &str = "2026-12-31T12:00:00+09:00";
    const LATER: &str = "2027-01-02T09:00:00+09:00";

    struct Root(PathBuf);

    impl Root {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("beckwell-projects-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            Self(path)
        }
    }

    impl Drop for Root {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn session(id: &str) -> Option<SessionRef> {
        Some(SessionRef { agent: "claude".into(), session_id: id.into() })
    }

    fn update(summary: &str) -> SummaryUpdate {
        SummaryUpdate { summary: summary.into(), status: None, replace_edited: false }
    }

    #[test]
    fn create_makes_a_dated_folder_with_the_record_and_the_summary() {
        let root = Root::new("create");

        let first = create(&root.0, "Fix: the Login/page", "Fix the login page", session("s-1"), NOW).unwrap();
        let second = create(&root.0, "fix the login page", "Again", None, NOW).unwrap();

        assert_eq!(first.project, "20261231-fix-the-login-page");
        assert_eq!(second.project, "20261231-fix-the-login-page-2");
        let record = read_record(Path::new(&first.path)).unwrap();
        assert_eq!((record.app.as_str(), record.started_at.as_str()), ("Beckwell", NOW));
        assert_eq!(record.sessions[0].session_id, "s-1");
        assert!(std::fs::read_to_string(Path::new(&first.path).join(SUMMARY_FILE)).unwrap().starts_with("# Fix the login page\n"));
    }

    #[test]
    fn topic_slug_keeps_other_languages_and_never_leaves_the_root() {
        assert_eq!(topic_slug("ログイン画面 の修正"), "ログイン画面-の修正");
        assert_eq!(topic_slug("../../etc"), "etc");
        assert_eq!(topic_slug("//"), "project");
        assert!(topic_slug(&"a".repeat(200)).len() <= TOPIC_MAX_CHARS);
    }

    #[test]
    fn prepare_keeps_files_the_user_edited() {
        let root = Root::new("prepare");
        prepare(&root.0).unwrap();
        assert_eq!(std::fs::read_to_string(root.0.join("CLAUDE.md")).unwrap(), "@AGENTS.md\n");
        std::fs::write(root.0.join("AGENTS.md"), "mine").unwrap();

        prepare(&root.0).unwrap();

        assert_eq!(std::fs::read_to_string(root.0.join("AGENTS.md")).unwrap(), "mine");
    }

    #[test]
    fn update_summary_adds_the_session_and_keeps_unknown_fields() {
        let root = Root::new("update");
        let info = create(&root.0, "x", "X", session("s-1"), NOW).unwrap();
        let path = Path::new(&info.path);
        let text = std::fs::read_to_string(path.join(RECORD_FILE)).unwrap().replacen('{', "{\"future\": 1,", 1);
        std::fs::write(path.join(RECORD_FILE), text).unwrap();

        let done = SummaryUpdate { status: Some("done".into()), ..update("It works") };
        update_summary(&root.0, &info.project, done, session("s-2"), LATER).unwrap();
        update_summary(&root.0, &info.project, update("It works"), session("s-2"), LATER).unwrap();

        let record = read_record(path).unwrap();
        assert_eq!(record.sessions.iter().map(|s| s.session_id.as_str()).collect::<Vec<_>>(), ["s-1", "s-2"]);
        assert_eq!((record.status.as_str(), record.updated_at.as_str()), ("done", LATER));
        assert_eq!(record.extra["future"], 1);
        assert_eq!(std::fs::read_to_string(path.join(SUMMARY_FILE)).unwrap(), "# X\n\nIt works\n");
    }

    #[test]
    fn update_summary_does_not_replace_a_file_the_user_edited_unless_asked() {
        let root = Root::new("edited");
        let info = create(&root.0, "x", "X", None, NOW).unwrap();
        let summary = Path::new(&info.path).join(SUMMARY_FILE);
        std::fs::write(&summary, "my notes").unwrap();

        let refused = update_summary(&root.0, &info.project, update("new"), None, LATER);
        assert!(refused.unwrap_err().contains("replace_edited"));
        assert_eq!(std::fs::read_to_string(&summary).unwrap(), "my notes");

        let replace = SummaryUpdate { replace_edited: true, ..update("new") };
        update_summary(&root.0, &info.project, replace, None, LATER).unwrap();
        assert_eq!(std::fs::read_to_string(&summary).unwrap(), "# X\n\nnew\n");
    }

    #[test]
    fn update_summary_refuses_names_outside_the_root_and_bad_input() {
        let root = Root::new("names");
        let info = create(&root.0, "x", "X", None, NOW).unwrap();
        for name in ["..", "20261231-../x", "/etc", "20261231-missing", ""] {
            assert!(update_summary(&root.0, name, update("a"), None, NOW).unwrap_err().contains("Unknown project"), "{name}");
        }
        assert!(update_summary(&root.0, &info.project, update("  "), None, NOW).is_err());
        let bad = SummaryUpdate { status: Some("later".into()), ..update("a") };
        assert!(update_summary(&root.0, &info.project, bad, None, NOW).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_in_the_root_is_not_a_project() {
        let root = Root::new("symlink");
        let info = create(&root.0, "x", "X", None, NOW).unwrap();
        std::os::unix::fs::symlink(&info.path, root.0.join("20261231-link")).unwrap();
        assert!(project_dir(&root.0, "20261231-link").is_err());
        assert_eq!(search(&root.0, "").unwrap().len(), 1);
    }

    #[test]
    fn search_ranks_by_matching_words_then_by_time_and_skips_broken_records() {
        let root = Root::new("search");
        let login = create(&root.0, "login", "Login page", session("s-1"), NOW).unwrap();
        update_summary(&root.0, &login.project, update("The Session cookie expired too early"), None, NOW).unwrap();
        let cookie = create(&root.0, "banner", "Cookie banner", None, LATER).unwrap();
        let broken = create(&root.0, "broken", "Cookie", None, LATER).unwrap();
        std::fs::write(Path::new(&broken.path).join(RECORD_FILE), "{").unwrap();

        let names = |query: &str| search(&root.0, query).unwrap().into_iter().map(|m| m.project).collect::<Vec<_>>();

        assert_eq!(names("session COOKIE"), [login.project.clone(), cookie.project.clone()]);
        assert_eq!(names("cookie"), [cookie.project.clone(), login.project.clone()]);
        assert_eq!(names(""), [cookie.project, login.project]);
        assert!(names("nothing").is_empty());
        let found = search(&root.0, "expired").unwrap();
        assert!(found[0].snippet.contains("cookie expired"));
        assert_eq!(found[0].sessions, [SessionRef { agent: "claude".into(), session_id: "s-1".into() }]);
        assert!(search(&root.0.join("missing"), "x").unwrap().is_empty());
    }

    #[test]
    fn config_accepts_only_absolute_or_home_paths() {
        let read = |yaml: &str| serde_yaml::from_str::<ProjectsConfig>(yaml);
        assert_eq!(read("dir: /tmp/p").unwrap().root(), PathBuf::from("/tmp/p"));
        assert!(read("dir: ~/p").unwrap().root().is_absolute());
        assert_eq!(read("dir: ''").unwrap(), ProjectsConfig::default());
        assert!(ProjectsConfig::default().root().ends_with("beckwell-projects"));
        assert!(read("dir: projects").is_err());
        assert!(read("folder: /tmp").is_err());
    }
}
