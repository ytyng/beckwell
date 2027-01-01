//! Projects: a folder of records per piece of work (`projects` in config.yaml). A project chat tab
//! runs in the projects root, and the app's tools (src/lib/projects/) call the commands here.
//!
//! ```text
//! <root>/AGENTS.md, CLAUDE.md          how the folder is laid out, for sessions opened outside Beckwell
//! <root>/<YYYYMMDD>-<topic>/beckwell.json   the app's record (sessions). Written only by the app
//! <root>/<YYYYMMDD>-<topic>/PROJECT.md      the summary of the conversation, given by the agent
//! <root>/<YYYYMMDD>-<topic>/subagents/<id>-<turn>.md   what a sub-agent answered at the end of a turn
//! ```
//!
//! With `projects.indexDir` (off by default; meant for a folder in iCloud Drive), one file per project is
//! also written to `<indexDir>/<machine>/<project>.md`, so that another machine can find it. Each
//! machine writes only its own folder, and reads the others.
//!
//! Agents can write in these folders, some of them only here (their sandbox), while the app can write
//! anywhere. So symlinks are never followed: writes go to a new file that is renamed into place, and
//! reads take only regular files.
//!
//! The summary is not named AGENTS.md: Codex loads that as instructions, so text collected during
//! the work would turn into instructions.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::project_approvals::{Approvals, ConfirmPolicy, Request};
use crate::settings::write_file_atomically;

#[path = "projects_remote.rs"]
mod remote;

pub use remote::check_target;

const RECORD_FILE: &str = "beckwell.json";
const SUMMARY_FILE: &str = "PROJECT.md";
const SUBAGENTS_DIR: &str = "subagents";
const DEFAULT_ROOT: &str = "~/beckwell-projects";
const TOPIC_MAX_CHARS: usize = 40;
const TITLE_MAX_CHARS: usize = 200;
const SUMMARY_MAX_BYTES: usize = 256 * 1024;
const READ_MAX_BYTES: u64 = 4 * 1024 * 1024;
const REPORT_MAX_BYTES: usize = 1024 * 1024;
const DEFAULT_MAX_SUBAGENTS: u32 = 4;
const PREVIEW_MAX_BYTES: u64 = 50 * 1024 * 1024;
const INDEX_TIMEOUT: Duration = Duration::from_secs(10);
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
    /// How many sub-agents may work at the same time. 4 when omitted
    pub max_subagents: Option<u32>,
    /// The folder shared between machines. Nothing is written there when omitted
    pub index_dir: Option<String>,
    /// When the user is asked before a sub-agent starts
    #[serde(default)]
    pub confirm_subagents: ConfirmPolicy,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RawProjects {
    dir: Option<String>,
    max_subagents: Option<u32>,
    index_dir: Option<String>,
    #[serde(default)]
    confirm_subagents: ConfirmPolicy,
}

impl TryFrom<RawProjects> for ProjectsConfig {
    type Error = String;

    fn try_from(raw: RawProjects) -> Result<Self, Self::Error> {
        let path = |key: &str, dir: Option<String>| match dir.filter(|dir| !dir.trim().is_empty()) {
            // A relative path would depend on where the app was started
            Some(dir) if !Path::new(&crate::target::expand_home(&dir)).is_absolute() => Err(format!("{key}: use an absolute path or one starting with ~/")),
            dir => Ok(dir),
        };
        let dir = path("projects.dir", raw.dir)?;
        let index_dir = path("projects.indexDir", raw.index_dir)?;
        if raw.max_subagents.is_some_and(|max| !(1..=16).contains(&max)) {
            return Err("projects.maxSubagents: use a number from 1 to 16".into());
        }
        Ok(Self { dir, max_subagents: raw.max_subagents, index_dir, confirm_subagents: raw.confirm_subagents })
    }
}

impl ProjectsConfig {
    fn root(&self) -> PathBuf {
        PathBuf::from(crate::target::expand_home(self.dir.as_deref().unwrap_or(DEFAULT_ROOT)))
    }

    fn index(&self) -> Option<Index> {
        let root = PathBuf::from(crate::target::expand_home(self.index_dir.as_deref()?));
        Some(Index { root, machine: machine_name() })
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

/// A session the main session handed a part of the work to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubagentRecord {
    id: u32,
    agent: String,
    title: String,
    cwd: String,
    read_only: bool,
    // Unknown until its first turn has ended
    #[serde(default)]
    session_id: Option<String>,
    // How its last turn ended. None while the first one is going
    #[serde(default)]
    outcome: Option<String>,
    #[serde(default)]
    turns: u32,
    // The key of the last report saved (TurnReport)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    last_report: Option<String>,
    started_at: String,
    updated_at: String,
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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    subagents: Vec<SubagentRecord>,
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
    // Why the shared index could not be written. The project itself is saved
    #[serde(skip_serializing_if = "Option::is_none")]
    index_error: Option<String>,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ProjectMatch {
    project: String,
    path: String,
    title: String,
    status: String,
    machine: String,
    // false: found in the shared index, so path is the index file and the project's files are not here
    on_this_machine: bool,
    started_at: String,
    updated_at: String,
    sessions: Vec<SessionRef>,
    snippet: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchResult {
    matches: Vec<ProjectMatch>,
    // Why the records of other machines may be missing
    #[serde(skip_serializing_if = "Option::is_none")]
    incomplete: Option<String>,
}

fn describe(action: &str, path: &Path, error: impl std::fmt::Display) -> String {
    format!("Failed to {action} {}: {error}", path.display())
}

/// The name of this machine, as it appears in the records and as its folder in the index.
pub fn machine_name() -> String {
    static NAME: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    NAME.get_or_init(|| {
        let name = system_name();
        folder_name(&name)
    })
    .clone()
}

fn folder_name(host: &str) -> String {
    // The host name can carry the domain of the network it is in
    let name: String = host.split('.').next().unwrap_or_default().chars().filter(|c| c.is_alphanumeric() || matches!(c, '-' | '_')).collect();
    if name.is_empty() { "unknown".into() } else { name }
}

fn system_name() -> String {
    // On macOS the host name follows what the network's DHCP says; this one does not
    #[cfg(target_os = "macos")]
    if let Ok(output) = std::process::Command::new("/usr/sbin/scutil").args(["--get", "LocalHostName"]).output() {
        let name = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if output.status.success() && !name.is_empty() {
            return name;
        }
    }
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
    name
}

struct Index {
    root: PathBuf,
    machine: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct IndexHeader {
    app: String,
    machine: String,
    project: String,
    title: String,
    status: String,
    started_at: String,
    updated_at: String,
    // Where the project is on that machine
    path: String,
    #[serde(default)]
    sessions: Vec<SessionRef>,
}

fn session_refs(sessions: &[SessionRecord]) -> Vec<SessionRef> {
    sessions.iter().map(|s| SessionRef { agent: s.agent.clone(), session_id: s.session_id.clone() }).collect()
}

impl Index {
    fn file(&self, project: &str) -> PathBuf {
        self.root.join(&self.machine).join(format!("{project}.md"))
    }

    fn write(&self, directory: &Path, project: &str) -> Result<(), String> {
        // The parent is not created: if iCloud Drive is off, that would make an ordinary folder in its
        // place which nothing ever syncs
        let folder = self.root.join(&self.machine);
        for path in [&self.root, &folder] {
            match std::fs::create_dir(path) {
                Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => return Err(describe("create", path, e)),
                _ => {}
            }
        }
        // The root is the user's own choice and may be a link; the folder in it is only ever made here
        if !std::fs::symlink_metadata(&folder).is_ok_and(|meta| meta.is_dir()) {
            return Err(format!("{} is not a directory", folder.display()));
        }
        let record = read_record(directory)?;
        let summary = read_plain(&directory.join(SUMMARY_FILE)).map_err(|e| describe("read", &directory.join(SUMMARY_FILE), e))?;
        write_file_atomically(&self.file(project), &index_text(&self.machine, project, &directory.to_string_lossy(), &record, &summary)?)
    }

    // Writes the projects that are missing or changed since: ones from before the index was turned on,
    // and summaries the user edited
    fn catch_up(&self, root: &Path) {
        let modified = |path: &Path| std::fs::metadata(path).and_then(|meta| meta.modified()).ok();
        for (project, directory) in project_dirs(root).unwrap_or_default() {
            let changed = modified(&directory.join(SUMMARY_FILE)).max(modified(&directory.join(RECORD_FILE)));
            if modified(&self.file(&project)) >= changed {
                continue;
            }
            if let Err(e) = self.write(&directory, &project) {
                eprintln!("[projects] {e}");
            }
        }
    }

    // The files of the other machines
    fn files(&self) -> Result<Vec<PathBuf>, String> {
        let machines = match std::fs::read_dir(&self.root) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(describe("read", &self.root, e)),
        };
        let mut files = Vec::new();
        for machine in machines.flatten() {
            if machine.file_name().to_string_lossy() == self.machine.as_str() || !machine.file_type().is_ok_and(|t| t.is_dir()) {
                continue;
            }
            let Ok(entries) = std::fs::read_dir(machine.path()) else { continue };
            files.extend(entries.flatten().map(|entry| entry.path()).filter(|path| path.extension().is_some_and(|e| e == "md")));
        }
        // The names start with the date. Newest first, in case the time runs out
        files.sort_by(|a, b| b.file_name().cmp(&a.file_name()));
        Ok(files)
    }

    // Reading a file iCloud has moved out of this machine waits for the download, for ever when offline.
    // So it is done on a thread that is left behind when the time is up
    fn search(&self, words: &[String], timeout: Duration) -> (Vec<(usize, ProjectMatch)>, Option<String>) {
        let files = match self.files() {
            Ok(files) => files,
            Err(e) => return (Vec::new(), Some(e)),
        };
        let total = files.len();
        let (sender, receiver) = std::sync::mpsc::channel();
        let words = words.to_vec();
        std::thread::spawn(move || {
            for path in files {
                if sender.send(match_index_file(&path, &words)).is_err() {
                    break;
                }
            }
        });
        let deadline = Instant::now() + timeout;
        let mut found = Vec::new();
        let mut unread = 0;
        for done in 0..total {
            match receiver.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                Ok(Ok(item)) => found.extend(item),
                Ok(Err(())) => unread += 1,
                Err(_) => {
                    unread += total - done;
                    break;
                }
            }
        }
        let incomplete = (unread > 0).then(|| format!("{unread} of {total} records of other machines could not be read (iCloud may still be downloading them)"));
        (found, incomplete)
    }
}

fn index_text(machine: &str, project: &str, path: &str, record: &ProjectRecord, summary: &str) -> Result<String, String> {
    let header = IndexHeader {
        app: record.app.clone(),
        machine: machine.into(),
        project: project.into(),
        title: record.title.clone(),
        status: record.status.clone(),
        started_at: record.started_at.clone(),
        updated_at: record.updated_at.clone(),
        path: path.into(),
        sessions: session_refs(&record.sessions),
    };
    let header = serde_yaml::to_string(&header).map_err(|e| e.to_string())?;
    Ok(format!("---\n{header}---\n\n{summary}"))
}

fn match_index_file(path: &Path, words: &[String]) -> Result<Option<(usize, ProjectMatch)>, ()> {
    match_index_text(&path.to_string_lossy(), &read_plain(path).map_err(|_| ())?, words)
}

// None: it does not match. Err: it is not an index file
fn match_index_text(path: &str, text: &str, words: &[String]) -> Result<Option<(usize, ProjectMatch)>, ()> {
    let (header, summary) = text.strip_prefix("---\n").and_then(|rest| rest.split_once("\n---\n")).ok_or(())?;
    let header: IndexHeader = serde_yaml::from_str(header).map_err(|_| ())?;
    let Some(score) = score(&header.project, &header.title, summary, words) else { return Ok(None) };
    let item = ProjectMatch {
        project: header.project,
        path: path.into(),
        title: header.title,
        status: header.status,
        machine: header.machine,
        on_this_machine: false,
        started_at: header.started_at,
        updated_at: header.updated_at,
        sessions: header.sessions,
        snippet: snippet(summary, words),
    };
    Ok(Some((score, item)))
}

// How many of the words are in it. None when there are words and none is
fn score(project: &str, title: &str, summary: &str, words: &[String]) -> Option<usize> {
    let text = format!("{project}\n{title}\n{summary}").to_lowercase();
    let score = words.iter().filter(|word| text.contains(word.as_str())).count();
    (score > 0 || words.is_empty()).then_some(score)
}

fn project_dirs(root: &Path) -> Result<Vec<(String, PathBuf)>, String> {
    let entries = match std::fs::read_dir(root) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(describe("read", root, e)),
    };
    Ok(entries
        .flatten()
        .filter_map(|entry| {
            let project = entry.file_name().to_string_lossy().into_owned();
            project_dir(root, &project).ok().map(|directory| (project, directory))
        })
        .collect())
}

// FNV-1a. It only detects edits, and unlike std's hasher the value is the same in every build
pub fn content_hash(text: &str) -> String {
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

fn unknown_project(project: &str) -> String {
    format!("Unknown project: {project}. Use the project name returned by create_project or search_projects")
}

fn is_project_name(project: &str) -> bool {
    project.split_once('-').is_some_and(|(date, topic)| is_date(date) && !topic.is_empty()) && !project.contains(['/', '\\', ':']) && !project.contains(char::is_control)
}

// The names come from an agent, so only a folder directly under the root with the app's record in it
// is accepted (a symlink could lead anywhere)
fn project_dir(root: &Path, project: &str) -> Result<PathBuf, String> {
    let unknown = || unknown_project(project);
    if !is_project_name(project) {
        return Err(unknown());
    }
    let path = root.join(project);
    let is_directory = std::fs::symlink_metadata(&path).is_ok_and(|meta| meta.is_dir());
    if !is_directory || !is_plain_file(&path.join(RECORD_FILE)) {
        return Err(unknown());
    }
    Ok(path)
}

fn read_record(directory: &Path) -> Result<ProjectRecord, String> {
    let path = directory.join(RECORD_FILE);
    let text = read_plain(&path).map_err(|e| describe("read", &path, e))?;
    serde_json::from_str(&text).map_err(|e| describe("parse", &path, e))
}

fn record_text(record: &ProjectRecord) -> Result<String, String> {
    serde_json::to_string_pretty(record).map(|text| format!("{text}\n")).map_err(|e| e.to_string())
}

fn write_record(directory: &Path, record: &ProjectRecord) -> Result<(), String> {
    write_file_atomically(&directory.join(RECORD_FILE), &record_text(record)?)
}

fn add_session(record: &mut ProjectRecord, session: Option<SessionRef>, now: &str) {
    let Some(session) = session else { return };
    if record.sessions.iter().any(|s| s.session_id == session.session_id) {
        return;
    }
    record.sessions.push(SessionRecord { agent: session.agent, session_id: session.session_id, started_at: now.into() });
}

// Reads a file an agent could have replaced. Opening a FIFO would wait forever, and a symlink could
// lead to a file the agent itself may not read
fn read_plain(path: &Path) -> std::io::Result<String> {
    Ok(String::from_utf8_lossy(&read_plain_bytes(path, READ_MAX_BYTES)?).into_owned())
}

fn read_plain_bytes(path: &Path, max: u64) -> std::io::Result<Vec<u8>> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(not(unix))]
    if std::fs::symlink_metadata(path)?.is_symlink() {
        return Err(std::io::Error::other("it is a symbolic link"));
    }
    read_regular(options.open(path)?, max)
}

fn read_regular(file: std::fs::File, max: u64) -> std::io::Result<Vec<u8>> {
    use std::io::Read;
    if !file.metadata()?.is_file() {
        return Err(std::io::Error::other("it is not a regular file"));
    }
    let mut bytes = Vec::new();
    file.take(max + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > max {
        return Err(std::io::Error::other("it is too large"));
    }
    Ok(bytes)
}

fn is_plain_file(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|meta| meta.is_file())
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

/// The title in one line, and the folder name (without the number a second one of the same name gets).
fn new_names(topic: &str, title: &str, now: &str) -> Result<(String, String), String> {
    let title = one_line(title, TITLE_MAX_CHARS);
    if title.is_empty() {
        return Err("The title is empty".into());
    }
    let date: String = now.chars().take(10).filter(|c| *c != '-').collect();
    if !is_date(&date) {
        return Err(format!("Invalid time: {now}"));
    }
    Ok((title, format!("{date}-{}", topic_slug(topic))))
}

fn new_record(title: &str, machine: &str, session: Option<SessionRef>, now: &str) -> (ProjectRecord, String) {
    let text = summary_text(title, "(No summary yet)");
    let mut record = ProjectRecord {
        version: 1,
        app: "Beckwell".into(),
        machine: machine.into(),
        title: title.into(),
        status: "active".into(),
        started_at: now.into(),
        updated_at: now.into(),
        sessions: Vec::new(),
        subagents: Vec::new(),
        summary_hash: Some(content_hash(&text)),
        extra: Default::default(),
    };
    add_session(&mut record, session, now);
    (record, text)
}

/// `now` is the local time with its offset (ISO 8601), given by the frontend.
fn create(root: &Path, topic: &str, title: &str, session: Option<SessionRef>, now: &str) -> Result<ProjectInfo, String> {
    let (title, base) = new_names(topic, title, now)?;
    prepare(root)?;
    let _lock = WRITE_LOCK.lock().unwrap_or_else(|p| p.into_inner());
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
    let (record, text) = new_record(&title, &machine_name(), session, now);
    write_file_atomically(&directory.join(SUMMARY_FILE), &text)?;
    write_record(&directory, &record)?;
    Ok(ProjectInfo { project, path: directory.to_string_lossy().into_owned(), title, index_error: None })
}

// Changes the record and returns the new PROJECT.md. current is the one there now, path is only for the message
fn apply_summary(record: &mut ProjectRecord, current: Option<&str>, path: &str, update: SummaryUpdate, session: Option<SessionRef>, now: &str) -> Result<String, String> {
    if update.summary.trim().is_empty() {
        return Err("The summary is empty".into());
    }
    if update.summary.len() > SUMMARY_MAX_BYTES {
        return Err(format!("The summary is too long (up to {} KB)", SUMMARY_MAX_BYTES / 1024));
    }
    if update.status.as_deref().is_some_and(|status| status != "active" && status != "done") {
        return Err("status must be \"active\" or \"done\"".into());
    }
    let edited = current.is_some_and(|text| record.summary_hash.as_deref() != Some(content_hash(text).as_str()));
    if edited && !update.replace_edited {
        return Err(format!(
            "{path} was edited outside of this tool, so it was not replaced. Read it, carry the edits over into the summary, and call again with replace_edited: true"
        ));
    }
    let text = summary_text(&record.title, &update.summary);
    record.summary_hash = Some(content_hash(&text));
    if let Some(status) = update.status {
        record.status = status;
    }
    record.updated_at = now.into();
    add_session(record, session, now);
    Ok(text)
}

fn update_summary(root: &Path, project: &str, update: SummaryUpdate, session: Option<SessionRef>, now: &str) -> Result<ProjectInfo, String> {
    let _lock = WRITE_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let directory = project_dir(root, project)?;
    let mut record = read_record(&directory)?;
    let path = directory.join(SUMMARY_FILE);
    let current = match read_plain(&path) {
        Ok(text) => Some(text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(describe("read", &path, e)),
    };
    let text = apply_summary(&mut record, current.as_deref(), &path.to_string_lossy(), update, session, now)?;
    write_file_atomically(&path, &text)?;
    write_record(&directory, &record)?;
    Ok(ProjectInfo { project: project.into(), path: directory.to_string_lossy().into_owned(), title: record.title, index_error: None })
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

fn query_words(query: &str) -> Vec<String> {
    query.to_lowercase().split_whitespace().map(String::from).collect()
}

fn match_project(project: String, path: String, record: ProjectRecord, summary: &str, words: &[String]) -> Option<(usize, ProjectMatch)> {
    let score = score(&project, &record.title, summary, words)?;
    let item = ProjectMatch {
        path,
        project,
        title: record.title,
        status: record.status,
        machine: record.machine,
        on_this_machine: true,
        started_at: record.started_at,
        updated_at: record.updated_at,
        sessions: session_refs(&record.sessions),
        snippet: snippet(summary, words),
    };
    Some((score, item))
}

fn best_matches(mut found: Vec<(usize, ProjectMatch)>) -> Vec<ProjectMatch> {
    found.sort_by(|(a_score, a), (b_score, b)| b_score.cmp(a_score).then_with(|| b.updated_at.cmp(&a.updated_at)).then_with(|| b.project.cmp(&a.project)));
    found.into_iter().take(SEARCH_LIMIT).map(|(_, item)| item).collect()
}

/// The projects containing the most of the words in `query`, newest first among equals. An empty
/// query lists the latest ones.
fn search(root: &Path, index: Option<&Index>, query: &str) -> Result<SearchResult, String> {
    let words = query_words(query);
    let mut found = Vec::new();
    for (project, directory) in project_dirs(root)? {
        // One broken record must not hide the others
        let Ok(record) = read_record(&directory) else { continue };
        let summary = read_plain(&directory.join(SUMMARY_FILE)).unwrap_or_default();
        found.extend(match_project(project, directory.to_string_lossy().into_owned(), record, &summary, &words));
    }
    let (others, incomplete) = index.map(|index| index.search(&words, INDEX_TIMEOUT)).unwrap_or_default();
    found.extend(others);
    Ok(SearchResult { matches: best_matches(found), incomplete })
}

/// Where a sub-agent would work.
#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Workplace {
    cwd: String,
    // The git working tree cwd is in (a linked worktree is its own), or cwd itself outside git. Two
    // sub-agents changing files in the same one would mix up their changes
    tree: String,
    max_subagents: u32,
    confirm: ConfirmPolicy,
    // Whether the user has allowed this project to use cwd (for changing files, unless read-only)
    allowed: bool,
    // The target starts agents without permission prompts (told on the card)
    skip_permissions: bool,
}

// Whether a is b, whatever the paths look like (macOS shows the same folders under /System/Volumes/Data too)
fn is_same_directory(a: &Path, b: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if let (Ok(a), Ok(b)) = (std::fs::metadata(a), std::fs::metadata(b)) {
            return a.dev() == b.dev() && a.ino() == b.ino();
        }
    }
    a == b
}

const DATA_VOLUME: &str = "/System/Volumes/Data";

// The home folder, one above it, or the volume it is on
fn is_too_wide(directory: &Path, home: &Path) -> bool {
    directory.parent().is_none() || is_same_directory(directory, Path::new(DATA_VOLUME)) || home.ancestors().any(|above| is_same_directory(above, directory))
}

// The real path, with macOS's second name of the same folder taken away, so that one folder has one name
fn real_directory(directory: &Path) -> Result<PathBuf, String> {
    let real = directory.canonicalize().map_err(|e| describe("open", directory, e))?;
    let short = real.strip_prefix(DATA_VOLUME).ok().map(|rest| Path::new("/").join(rest));
    Ok(short.filter(|short| is_same_directory(short, &real)).unwrap_or(real))
}

fn workplace(root: &Path, project: &str, cwd: Option<&str>) -> Result<(PathBuf, PathBuf), String> {
    let directory = match cwd.map(str::trim).filter(|cwd| !cwd.is_empty()) {
        Some(cwd) => PathBuf::from(crate::target::expand_home(cwd)),
        None => project_dir(root, project)?,
    };
    project_dir(root, project)?;
    if !directory.is_absolute() {
        return Err("cwd must be an absolute path or start with ~/".into());
    }
    let physical = real_directory(&directory)?;
    if !physical.is_dir() {
        return Err(format!("{} is not a directory", physical.display()));
    }
    // An agent there could reach everything of the user's, which no single task needs
    let home = dirs::home_dir().and_then(|home| home.canonicalize().ok()).ok_or("Could not find the home directory")?;
    if is_too_wide(&physical, &home) {
        return Err(format!("{} is too wide. Choose the repository or folder the task is about", physical.display()));
    }
    let tree = physical.ancestors().find(|d| std::fs::symlink_metadata(d.join(".git")).is_ok()).unwrap_or(&physical).to_path_buf();
    Ok((physical, tree))
}

fn path_text(path: &Path) -> String {
    crate::target::plain_path(path.to_path_buf()).to_string_lossy().into_owned()
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewSubagent {
    agent: crate::target::Agent,
    title: String,
    cwd: String,
    read_only: bool,
}

fn apply_subagent(record: &mut ProjectRecord, new: NewSubagent, now: &str) -> Result<SubagentRecord, String> {
    let title = one_line(&new.title, TITLE_MAX_CHARS);
    if title.is_empty() {
        return Err("The title is empty".into());
    }
    let agent = serde_json::to_value(new.agent).ok().and_then(|v| v.as_str().map(String::from)).ok_or("Unknown agent")?;
    let subagent = SubagentRecord {
        id: record.subagents.iter().map(|s| s.id).max().unwrap_or(0) + 1,
        agent,
        title,
        cwd: new.cwd,
        read_only: new.read_only,
        session_id: None,
        outcome: None,
        turns: 0,
        last_report: None,
        started_at: now.into(),
        updated_at: now.into(),
    };
    record.subagents.push(subagent.clone());
    record.updated_at = now.into();
    Ok(subagent)
}

fn add_subagent(root: &Path, project: &str, new: NewSubagent, now: &str) -> Result<SubagentRecord, String> {
    let _lock = WRITE_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let directory = project_dir(root, project)?;
    let mut record = read_record(&directory)?;
    let subagent = apply_subagent(&mut record, new, now)?;
    write_record(&directory, &record)?;
    Ok(subagent)
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnReport {
    outcome: String,
    text: String,
    session_id: Option<String>,
    // Tells a report sent again apart from a new one (the first try may have been saved although its answer was lost)
    #[serde(default)]
    key: Option<String>,
}

fn report_name(id: u32, turn: u32) -> String {
    format!("{SUBAGENTS_DIR}/{id}-{turn}.md")
}

// Changes the record and returns the turn and the text of its file. None: this report is saved already
fn apply_report(record: &mut ProjectRecord, id: u32, report: TurnReport, now: &str) -> Result<(u32, Option<String>), String> {
    let subagent = record.subagents.iter_mut().find(|s| s.id == id).ok_or_else(|| format!("Unknown sub-agent: {id}"))?;
    if report.key.is_some() && report.key == subagent.last_report {
        return Ok((subagent.turns, None));
    }
    let mut text = report.text;
    if text.len() > REPORT_MAX_BYTES {
        let end = (0..=REPORT_MAX_BYTES).rev().find(|i| text.is_char_boundary(*i)).unwrap_or(0);
        text.truncate(end);
        text.push_str("\n\n(cut here: too long)");
    }
    subagent.turns += 1;
    subagent.outcome = Some(one_line(&report.outcome, 40));
    subagent.updated_at = now.into();
    subagent.last_report = report.key;
    if report.session_id.is_some() {
        subagent.session_id = report.session_id;
    }
    let header = format!("# {}\n\n- Agent: {}\n- Folder: {}\n- Turn {} ended: {now} ({})\n", subagent.title, subagent.agent, subagent.cwd, subagent.turns, report.outcome);
    let turn = subagent.turns;
    record.updated_at = now.into();
    Ok((turn, Some(format!("{header}\n---\n\n{}\n", text.trim()))))
}

// One file per turn, so an earlier answer is never lost
fn save_report(root: &Path, project: &str, id: u32, report: TurnReport, now: &str) -> Result<String, String> {
    let _lock = WRITE_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let directory = project_dir(root, project)?;
    let mut record = read_record(&directory)?;
    let (turn, text) = apply_report(&mut record, id, report, now)?;
    let path = directory.join(report_name(id, turn));
    if let Some(text) = text {
        let reports = directory.join(SUBAGENTS_DIR);
        match std::fs::create_dir(&reports) {
            Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => return Err(describe("create", &reports, e)),
            _ if !std::fs::symlink_metadata(&reports).is_ok_and(|meta| meta.is_dir()) => return Err(format!("{} is not a directory", reports.display())),
            _ => {}
        }
        write_file_atomically(&path, &text)?;
        write_record(&directory, &record)?;
    }
    Ok(path.to_string_lossy().into_owned())
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SubagentReport {
    #[serde(flatten)]
    record: SubagentRecord,
    // The answer of its last turn. None before the first one has ended
    report: Option<String>,
    report_path: Option<String>,
}

fn read_subagent(root: &Path, project: &str, id: u32) -> Result<SubagentReport, String> {
    let directory = project_dir(root, project)?;
    let record = read_record(&directory)?.subagents.into_iter().find(|s| s.id == id).ok_or_else(|| format!("Unknown sub-agent: {id}"))?;
    if record.turns == 0 {
        return Ok(SubagentReport { record, report: None, report_path: None });
    }
    let path = directory.join(report_name(id, record.turns));
    let report = read_plain(&path).map_err(|e| describe("read", &path, e))?;
    Ok(SubagentReport { record, report: Some(report), report_path: Some(path.to_string_lossy().into_owned()) })
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SummaryUpdate {
    summary: String,
    status: Option<String>,
    #[serde(default)]
    replace_edited: bool,
}

// Runs a task on the projects of a target: local on this machine's folder, remote on the one over ssh
async fn on_target<T: Send + 'static>(
    target: Option<String>,
    local: impl FnOnce(&Path) -> Result<T, String> + Send + 'static,
    on_remote: impl FnOnce(&remote::Remote) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let (target, _) = crate::resolve_target(target.as_deref())?;
        if target.is_local() {
            local(&crate::load_config()?.projects.root())
        } else {
            on_remote(&remote::Remote::open(&target, false)?)
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Creates the projects root if needed and returns it (the working directory of a project tab).
#[tauri::command]
pub async fn projects_prepare(target: Option<String>) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let (target, _) = crate::resolve_target(target.as_deref())?;
        if !target.is_local() {
            return remote::Remote::open(&target, true)?.prepare();
        }
        let config = crate::load_config()?.projects;
        let root = config.root();
        prepare(&root)?;
        let text = root.to_string_lossy().into_owned();
        if let Some(index) = config.index() {
            std::thread::spawn(move || index.catch_up(&root));
        }
        Ok(text)
    })
    .await
    .map_err(|e| e.to_string())?
}

// The index is a copy, so a failure is told but does not undo what was saved
fn with_index(mut info: ProjectInfo) -> Result<ProjectInfo, String> {
    if let Some(index) = crate::load_config()?.projects.index() {
        info.index_error = index.write(Path::new(&info.path), &info.project).err();
    }
    Ok(info)
}

#[tauri::command]
pub async fn project_create(target: Option<String>, topic: String, title: String, session: Option<SessionRef>, now: String) -> Result<ProjectInfo, String> {
    let again = (topic.clone(), title.clone(), session.clone(), now.clone());
    on_target(target, move |root| with_index(create(root, &topic, &title, session, &now)?), move |remote| remote.create(&again.0, &again.1, again.2, &again.3)).await
}

#[tauri::command]
pub async fn project_update_summary(target: Option<String>, project: String, update: SummaryUpdate, session: Option<SessionRef>, now: String) -> Result<ProjectInfo, String> {
    let again = (project.clone(), update.clone(), session.clone(), now.clone());
    on_target(target, move |root| with_index(update_summary(root, &project, update, session, &now)?), move |remote| remote.update_summary(&again.0, again.1, again.2, &again.3)).await
}

#[tauri::command]
pub async fn project_search(target: Option<String>, query: String) -> Result<SearchResult, String> {
    let again = query.clone();
    on_target(target, move |root| search(root, crate::load_config()?.projects.index().as_ref(), &query), move |remote| remote.search(&again)).await
}

/// One entry of a folder in the file explorer.
#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FileEntry {
    name: String,
    directory: bool,
    size: u64,
    // Seconds since 1970
    modified: Option<u64>,
}

// What the paths of the explorer are relative to
enum Base {
    // The projects folder. Only what is inside a project is shown
    Projects(PathBuf),
    // The folder the agent of any other chat works in
    Folder(PathBuf),
}

impl Base {
    fn root(&self) -> &Path {
        let (Base::Projects(root) | Base::Folder(root)) = self;
        root
    }
}

// Where a path of the explorer is: inside a project or the folder, with no symlink on the way. A link planted by
// an agent could otherwise show, or open, a file elsewhere as if it belonged there
fn explorer_path(base: &Base, path: &str) -> Result<PathBuf, String> {
    let (mut current, rest) = match base {
        Base::Projects(root) => {
            let (project, rest) = path.split_once('/').map_or((path, None), |(project, rest)| (project, Some(rest)));
            (project_dir(root, project)?, rest)
        }
        Base::Folder(root) => (root.clone(), (!path.is_empty()).then_some(path)),
    };
    for part in rest.into_iter().flat_map(|rest| rest.split('/')) {
        if part.is_empty() || part == "." || part == ".." || (cfg!(windows) && part.contains(['\\', ':'])) {
            return Err(format!("Invalid path: {path}"));
        }
        current.push(part);
        let meta = std::fs::symlink_metadata(&current).map_err(|e| describe("open", &current, e))?;
        if meta.is_symlink() {
            return Err(format!("{} is a symbolic link", current.display()));
        }
    }
    Ok(current)
}

fn list_files(base: &Base, path: &str) -> Result<Vec<FileEntry>, String> {
    if let (Base::Projects(root), "") = (base, path) {
        // The names start with the date: newest first
        let mut names: Vec<String> = project_dirs(root)?.into_iter().map(|(name, _)| name).collect();
        names.sort_by(|a, b| b.cmp(a));
        return Ok(names.into_iter().map(|name| FileEntry { name, directory: true, size: 0, modified: None }).collect());
    }
    let directory = explorer_path(base, path)?;
    let mut entries: Vec<FileEntry> = std::fs::read_dir(&directory)
        .map_err(|e| describe("read", &directory, e))?
        .flatten()
        .filter_map(|entry| {
            // DirEntry::metadata does not follow symlinks
            let meta = entry.metadata().ok().filter(|meta| meta.is_file() || meta.is_dir())?;
            let modified = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs());
            Some(FileEntry { name: entry.file_name().into_string().ok()?, directory: meta.is_dir(), size: meta.len(), modified })
        })
        .filter(|entry| entry.name != ".DS_Store")
        .collect();
    sort_files(&mut entries);
    Ok(entries)
}

fn sort_files(entries: &mut [FileEntry]) {
    entries.sort_by(|a, b| b.directory.cmp(&a.directory).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
}

// "Open" hands a file made by an agent to another app, so programs and scripts, which that would run, are left out
const OPENABLE: [&str; 27] = [
    "md", "markdown", "txt", "log", "json", "yaml", "yml", "csv", "tsv", "pdf", "png", "jpg", "jpeg", "gif", "webp", "heic", "xlsx", "xls",
    "ods", "docx", "doc", "pptx", "ppt", "numbers", "pages", "mp4", "mp3",
];

// The default app is chosen by the extension, unless the file itself names another one or can be run
fn chooses_its_own_app(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if std::fs::metadata(path).map_or(true, |meta| meta.permissions().mode() & 0o111 != 0) {
            return true;
        }
    }
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::ffi::OsStrExt;
        let Ok(name) = std::ffi::CString::new(path.as_os_str().as_bytes()) else { return true };
        // OpenWith names an app, and FinderInfo holds the old type and creator codes, which can too
        for attribute in [c"com.apple.LaunchServices.OpenWith", c"com.apple.FinderInfo"] {
            let size = unsafe { libc::getxattr(name.as_ptr(), attribute.as_ptr(), std::ptr::null_mut(), 0, 0, libc::XATTR_NOFOLLOW) };
            if size >= 0 {
                return true;
            }
        }
    }
    #[cfg(not(unix))]
    let _ = path;
    false
}

fn is_openable(path: &Path) -> bool {
    path.extension().is_some_and(|e| OPENABLE.contains(&e.to_string_lossy().to_lowercase().as_str()))
}

// Runs a task on the files of a target: of the projects, or of a folder
async fn on_files<T: Send + 'static>(
    target: Option<String>,
    folder: Option<String>,
    local: impl FnOnce(&Base) -> Result<T, String> + Send + 'static,
    on_remote: impl FnOnce(&remote::Files) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let Some(folder) = folder else {
        return on_target(target, |root| local(&Base::Projects(root.to_path_buf())), |remote| on_remote(&remote.files())).await;
    };
    tauri::async_runtime::spawn_blocking(move || {
        let (target, _) = crate::resolve_target(target.as_deref())?;
        // The same folder as the agent's when it is started with this one ('' too)
        let folder = crate::agent_process::resolve_cwd(&target, Some(folder))?;
        match folder {
            Some(folder) if target.is_local() => local(&Base::Folder(folder.into())),
            folder => on_remote(&remote::Files::of_folder(&target, folder)),
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

// The commands for files take the folder the path is relative to. None: the projects folder

#[tauri::command]
pub async fn project_files(target: Option<String>, folder: Option<String>, path: String) -> Result<Vec<FileEntry>, String> {
    let again = path.clone();
    on_files(target, folder, move |base| list_files(base, &path), move |remote| remote.list(&again)).await
}

/// The content of a file, as raw bytes.
#[tauri::command]
pub async fn project_file_read(target: Option<String>, folder: Option<String>, path: String) -> Result<tauri::ipc::Response, String> {
    let again = path.clone();
    let read = move |base: &Base| {
        let path = explorer_path(base, &path)?;
        read_plain_bytes(&path, PREVIEW_MAX_BYTES).map_err(|e| describe("read", &path, e))
    };
    on_files(target, folder, read, move |remote| remote.read(&again)).await.map(tauri::ipc::Response::new)
}

/// Opens a file in the default app, or shows it (or a folder) in the file manager.
#[tauri::command]
pub async fn project_file_open(target: Option<String>, folder: Option<String>, path: String, reveal: bool) -> Result<(), String> {
    let open = move |base: &Base| {
        let path = if path.is_empty() { base.root().to_path_buf() } else { explorer_path(base, &path)? };
        if reveal {
            return tauri_plugin_opener::reveal_item_in_dir(&path).map_err(|e| describe("show", &path, e));
        }
        if !path.is_file() || !is_openable(&path) || chooses_its_own_app(&path) {
            return Err("This kind of file is not opened from here. Use Reveal".into());
        }
        tauri_plugin_opener::open_path(&path, None::<&str>).map_err(|e| describe("open", &path, e))
    };
    on_files(target, folder, open, |_| Err("Files on a target cannot be opened in an app here".into())).await
}

// Writes back the text of a Markdown file edited in the preview. original is what the edit started from: an agent may
// have changed the file since, and its work must not be lost
fn write_file(base: &Base, path: &str, text: &str, original: &str) -> Result<(), String> {
    check_edit(path, text)?;
    let _lock = WRITE_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let relative = path;
    let path = explorer_path(base, relative)?;
    let root = base.root();
    #[cfg(unix)]
    let saved = below::replace(root, &relative.split('/').collect::<Vec<_>>(), text, original);
    #[cfg(not(unix))]
    let saved = {
        let folders = relative.rsplit_once('/').map_or("", |(folders, _)| folders);
        let _held = hold(root, folders.split('/')).map_err(|e| describe("save", &path, e))?;
        match read_plain_bytes(&path, PREVIEW_MAX_BYTES) {
            Ok(current) if current == original.as_bytes() => return write_file_atomically(&path, text),
            other => other.map(|_| false),
        }
    };
    match saved {
        Ok(true) => Ok(()),
        Ok(false) => Err(EDIT_CONFLICT.into()),
        Err(e) => Err(describe("save", &path, e)),
    }
}

// Opens the folders on the way, so that none of them can be renamed or deleted (and so not swapped for a link) until the
// returned handles are closed: they do not share deleting. That sharing is checked only for handles that can read the folder
#[cfg(windows)]
fn hold<'a>(root: &Path, folders: impl Iterator<Item = &'a str>) -> std::io::Result<Vec<std::fs::File>> {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_LIST_DIRECTORY: u32 = 1;
    const FILE_SHARE_READ_WRITE: u32 = 3;
    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    let mut current = root.to_path_buf();
    let mut held = Vec::new();
    for folder in folders {
        current.push(folder);
        let handle = std::fs::OpenOptions::new()
            .access_mode(FILE_LIST_DIRECTORY)
            .share_mode(FILE_SHARE_READ_WRITE)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
            .open(&current)?;
        // false for a link
        if !handle.metadata()?.is_dir() {
            return Err(std::io::Error::other(format!("{} is not a directory", current.display())));
        }
        held.push(handle);
    }
    Ok(held)
}

// Replaces a file below the projects folder through open folders instead of paths: an agent can swap a folder for a
// symlink at any moment, also between a check of the path and the write
#[cfg(unix)]
mod below {
    use std::ffi::CString;
    use std::fs::File;
    use std::io::{Error, Result, Write};
    use std::os::fd::{AsRawFd, FromRawFd};
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;

    fn name(part: &str) -> Result<CString> {
        CString::new(part).map_err(|_| Error::other("the path has a null character"))
    }

    fn open(folder: &File, part: &str, flags: libc::c_int) -> Result<File> {
        let fd = unsafe { libc::openat(folder.as_raw_fd(), name(part)?.as_ptr(), flags | libc::O_NOFOLLOW | libc::O_CLOEXEC, 0o600 as libc::c_uint) };
        if fd < 0 {
            return Err(Error::last_os_error());
        }
        Ok(unsafe { File::from_raw_fd(fd) })
    }

    /// false: the file is no longer `original`, and stays as it is.
    pub fn replace(root: &Path, parts: &[&str], text: &str, original: &str) -> Result<bool> {
        let (last, folders) = parts.split_last().ok_or_else(|| Error::other("no file was given"))?;
        // The projects folder itself is the user's choice, and may be a link
        let mut folder = File::open(root)?;
        for part in folders {
            folder = open(&folder, part, libc::O_RDONLY | libc::O_DIRECTORY)?;
        }
        let temp = format!(".beckwell-{}.tmp", super::remote::new_mark());
        let mut file = open(&folder, &temp, libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL)?;
        let (from, to) = (name(&temp)?, name(last)?);
        let written = (|| {
            file.write_all(text.as_bytes())?;
            file.sync_all()?;
            // Compared last, so that there is next to no time for an agent to write in between
            let current = open(&folder, last, libc::O_RDONLY | libc::O_NONBLOCK)?;
            // Keep who can read it. Nothing else of the mode (an agent may have set it)
            file.set_permissions(std::fs::Permissions::from_mode(current.metadata()?.permissions().mode() & 0o777))?;
            if super::read_regular(current, super::PREVIEW_MAX_BYTES)? != original.as_bytes() {
                return Ok(false);
            }
            match unsafe { libc::renameat(folder.as_raw_fd(), from.as_ptr(), folder.as_raw_fd(), to.as_ptr()) } {
                0 => Ok(true),
                _ => Err(Error::last_os_error()),
            }
        })();
        if !matches!(written, Ok(true)) {
            unsafe { libc::unlinkat(folder.as_raw_fd(), from.as_ptr(), 0) };
        }
        written
    }
}

const EDIT_CONFLICT: &str = "The file was changed by something else since you opened it. Copy your text, then discard the edit to read the file again";

fn check_edit(path: &str, text: &str) -> Result<(), String> {
    let lower = path.to_lowercase();
    if !lower.ends_with(".md") && !lower.ends_with(".markdown") {
        return Err("Only Markdown files can be edited here".into());
    }
    if text.len() as u64 > READ_MAX_BYTES {
        return Err("The text is too long".into());
    }
    Ok(())
}

/// Saves a Markdown file edited in the preview.
#[tauri::command]
pub async fn project_file_write(target: Option<String>, folder: Option<String>, path: String, text: String, original: String) -> Result<(), String> {
    let again = (path.clone(), text.clone(), original.clone());
    on_files(target, folder, move |base| write_file(base, &path, &text, &original), move |remote| remote.write(&again.0, &again.1, &again.2)).await
}

/// The full path of a file or folder of the explorer.
#[tauri::command]
pub async fn project_path(target: Option<String>, folder: Option<String>, path: String) -> Result<String, String> {
    let again = path.clone();
    let full = move |base: &Base| if path.is_empty() { Ok(path_text(base.root())) } else { explorer_path(base, &path).map(|path| path_text(&path)) };
    on_files(target, folder, full, move |remote| remote.full_path(&again)).await
}

/// A project in the list of a new project tab.
#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ProjectEntry {
    project: String,
    title: String,
    status: String,
    updated_at: String,
    // Oldest first
    sessions: Vec<SessionRef>,
}

const LIST_LIMIT: usize = 300;

// The last updated first. One broken record must not hide the others
fn project_entries(records: impl Iterator<Item = (String, ProjectRecord)>) -> Vec<ProjectEntry> {
    let mut entries: Vec<ProjectEntry> = records
        .map(|(project, record)| ProjectEntry { project, title: record.title, status: record.status, updated_at: record.updated_at, sessions: session_refs(&record.sessions) })
        .collect();
    entries.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
    entries.truncate(LIST_LIMIT);
    entries
}

fn list_projects(root: &Path) -> Result<Vec<ProjectEntry>, String> {
    Ok(project_entries(project_dirs(root)?.into_iter().filter_map(|(name, directory)| Some((name, read_record(&directory).ok()?)))))
}

/// The projects, from their records.
#[tauri::command]
pub async fn project_list(target: Option<String>) -> Result<Vec<ProjectEntry>, String> {
    on_target(target, list_projects, |remote| remote.list_projects()).await
}

struct Place {
    cwd: String,
    tree: String,
    // The real path of the project folder
    owner: String,
    max_subagents: u32,
}

fn find_place(target: &crate::target::Target, config: &ProjectsConfig, project: &str, cwd: Option<&str>) -> Result<Place, String> {
    if !target.is_local() {
        let (cwd, tree, owner, max_subagents) = remote::Remote::open(target, false)?.workplace(project, cwd)?;
        return Ok(Place { cwd, tree, owner, max_subagents });
    }
    let root = config.root();
    let (directory, tree) = workplace(&root, project, cwd)?;
    let owner = path_text(&real_directory(&project_dir(&root, project)?)?);
    Ok(Place { cwd: path_text(&directory), tree: path_text(&tree), owner, max_subagents: config.max_subagents.unwrap_or(DEFAULT_MAX_SUBAGENTS) })
}

/// Checks where a sub-agent is to work, before it is recorded and started. Whether to ask the user is
/// this machine's setting, also for a target: agents on the target could change the target's settings.
#[tauri::command]
pub async fn project_workplace(target: Option<String>, project: String, cwd: Option<String>, read_only: bool, agent: Option<crate::target::Agent>, session: Option<String>) -> Result<Workplace, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let config = crate::load_config()?.projects;
        let (target, _) = crate::resolve_target(target.as_deref())?;
        if let Some(agent) = agent {
            remote::check_agent(&target, agent)?;
        }
        let place = find_place(&target, &config, &project, cwd.as_deref())?;
        let request = Request { target: &target.name, session: session.as_deref().unwrap_or_default(), project: &place.owner, cwd: &place.cwd, write: !read_only };
        let allowed = config.confirm_subagents != ConfirmPolicy::Never && Approvals::open(Some(&config.root()))?.allows(request);
        Ok(Workplace { tree: place.tree, max_subagents: place.max_subagents, confirm: config.confirm_subagents, allowed, skip_permissions: target.skip_permissions, cwd: place.cwd })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Remembers that the user allowed a session to use a working folder for a project. Called only from the user's press on
/// the card, with the real path `project_workplace` returned.
#[tauri::command]
pub async fn project_folder_allow(target: Option<String>, session: Option<String>, project: String, cwd: String, read_only: bool) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let config = crate::load_config()?.projects;
        let (target, _) = crate::resolve_target(target.as_deref())?;
        let place = find_place(&target, &config, &project, Some(&cwd))?;
        if place.cwd != cwd {
            return Err(format!("{cwd} is a different folder now"));
        }
        Approvals::open(Some(&config.root()))?.allow(Request { target: &target.name, session: session.as_deref().unwrap_or_default(), project: &place.owner, cwd: &cwd, write: !read_only })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn project_subagent_add(target: Option<String>, project: String, subagent: NewSubagent, now: String) -> Result<SubagentRecord, String> {
    let again = (project.clone(), subagent.clone(), now.clone());
    on_target(target, move |root| add_subagent(root, &project, subagent, &now), move |remote| remote.add_subagent(&again.0, again.1, &again.2)).await
}

/// Saves what a sub-agent answered at the end of a turn and returns the path of the file.
#[tauri::command]
pub async fn project_subagent_report(target: Option<String>, project: String, id: u32, report: TurnReport, now: String) -> Result<String, String> {
    let again = (project.clone(), report.clone(), now.clone());
    on_target(target, move |root| save_report(root, &project, id, report, &now), move |remote| remote.save_report(&again.0, id, again.1, &again.2)).await
}

#[tauri::command]
pub async fn project_subagent_read(target: Option<String>, project: String, id: u32) -> Result<SubagentReport, String> {
    let again = project.clone();
    on_target(target, move |root| read_subagent(root, &project, id), move |remote| remote.read_subagent(&again, id)).await
}

#[tauri::command]
pub async fn project_subagent_list(target: Option<String>, project: String) -> Result<Vec<SubagentRecord>, String> {
    let again = project.clone();
    on_target(target, move |root| Ok(read_record(&project_dir(root, &project)?)?.subagents), move |remote| remote.subagents(&again)).await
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

    fn find(root: &Path, query: &str) -> Vec<ProjectMatch> {
        search(root, None, query).unwrap().matches
    }

    fn update(summary: &str) -> SummaryUpdate {
        SummaryUpdate { summary: summary.into(), status: None, replace_edited: false }
    }

    fn projects(root: &Root) -> Base {
        Base::Projects(root.0.clone())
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

    #[test]
    fn an_edit_is_saved_only_over_the_text_it_started_from() {
        let root = Root::new("edit");
        let project = create(&root.0, "x", "X", None, NOW).unwrap().project;
        let (path, file) = (format!("{project}/a.md"), root.0.join(&project).join("a.md"));
        std::fs::write(&file, "one\r\n").unwrap();
        #[cfg(unix)]
        std::fs::set_permissions(&file, std::os::unix::fs::PermissionsExt::from_mode(0o4644)).unwrap();
        write_file(&projects(&root), &path, "two\r\n", "one\r\n").unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "two\r\n");
        #[cfg(unix)]
        assert_eq!(std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(&file).unwrap().permissions()) & 0o7777, 0o644);
        assert_eq!(write_file(&projects(&root), &path, "three", "one\r\n").unwrap_err(), EDIT_CONFLICT);
        assert!(write_file(&projects(&root), &format!("{project}/beckwell.json"), "{}", "").is_err());
        assert!(write_file(&projects(&root), &format!("{project}/../a.md"), "x", "").is_err());
        assert!(write_file(&projects(&root), &format!("{project}/new.md"), "x", "").is_err());
    }

    // explorer_path refuses links as well. This is for a folder swapped after that check
    #[test]
    #[cfg(unix)]
    fn a_save_does_not_follow_a_link_put_in_its_way() {
        use std::os::unix::fs::symlink;
        let root = Root::new("swap");
        let (inside, outside) = (root.0.join("p"), root.0.join("outside"));
        std::fs::create_dir_all(inside.join("real")).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("a.md"), "old").unwrap();
        std::fs::write(inside.join("real/a.md"), "old").unwrap();
        symlink(&outside, inside.join("folder")).unwrap();
        symlink(outside.join("a.md"), inside.join("real/link.md")).unwrap();
        assert!(below::replace(&root.0, &["p", "folder", "a.md"], "new", "old").is_err());
        assert!(below::replace(&root.0, &["p", "real", "link.md"], "new", "old").is_err());
        assert_eq!(std::fs::read_to_string(outside.join("a.md")).unwrap(), "old");
        assert!(!below::replace(&root.0, &["p", "real", "a.md"], "new", "other").unwrap());
        assert!(below::replace(&root.0, &["p", "real", "a.md"], "new", "old").unwrap());
        assert_eq!(std::fs::read_to_string(inside.join("real/a.md")).unwrap(), "new");
        // No temporary file is left
        assert_eq!(std::fs::read_dir(inside.join("real")).unwrap().count(), 2);
        assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 1);
    }

    #[test]
    fn the_list_has_the_last_updated_project_first_with_its_sessions() {
        let root = Root::new("list");
        assert!(list_projects(&root.0.join("none")).unwrap().is_empty());
        let old = create(&root.0, "old", "Old", session("a"), NOW).unwrap().project;
        let new = create(&root.0, "new", "New", None, NOW).unwrap().project;
        update_summary(&root.0, &old, update("text"), session("b"), "2099-01-01T00:00:00+09:00").unwrap();
        let broken = create(&root.0, "broken", "Broken", None, NOW).unwrap();
        std::fs::write(PathBuf::from(broken.path).join(RECORD_FILE), "{").unwrap();
        let list = list_projects(&root.0).unwrap();
        assert_eq!(list.iter().map(|e| e.project.as_str()).collect::<Vec<_>>(), [old.as_str(), new.as_str()]);
        assert_eq!(list[0].sessions.iter().map(|s| s.session_id.as_str()).collect::<Vec<_>>(), ["a", "b"]);
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_in_the_root_is_not_a_project() {
        let root = Root::new("symlink");
        let info = create(&root.0, "x", "X", None, NOW).unwrap();
        std::os::unix::fs::symlink(&info.path, root.0.join("20261231-link")).unwrap();
        assert!(project_dir(&root.0, "20261231-link").is_err());
        assert_eq!(find(&root.0, "").len(), 1);
    }

    #[test]
    fn search_ranks_by_matching_words_then_by_time_and_skips_broken_records() {
        let root = Root::new("search");
        let login = create(&root.0, "login", "Login page", session("s-1"), NOW).unwrap();
        update_summary(&root.0, &login.project, update("The Session cookie expired too early"), None, NOW).unwrap();
        let cookie = create(&root.0, "banner", "Cookie banner", None, LATER).unwrap();
        let broken = create(&root.0, "broken", "Cookie", None, LATER).unwrap();
        std::fs::write(Path::new(&broken.path).join(RECORD_FILE), "{").unwrap();

        let names = |query: &str| find(&root.0, query).into_iter().map(|m| m.project).collect::<Vec<_>>();

        assert_eq!(names("session COOKIE"), [login.project.clone(), cookie.project.clone()]);
        assert_eq!(names("cookie"), [cookie.project.clone(), login.project.clone()]);
        assert_eq!(names(""), [cookie.project, login.project]);
        assert!(names("nothing").is_empty());
        let found = find(&root.0, "expired");
        assert!(found[0].snippet.contains("cookie expired"));
        assert_eq!(found[0].sessions, [SessionRef { agent: "claude".into(), session_id: "s-1".into() }]);
        assert!(find(&root.0.join("missing"), "x").is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn links_planted_by_an_agent_are_neither_written_through_nor_read() {
        let root = Root::new("planted");
        let info = create(&root.0, "x", "X", None, NOW).unwrap();
        let directory = PathBuf::from(&info.path);
        let secret = root.0.join("secret");
        std::fs::write(&secret, "secret cookie").unwrap();
        // The names a predictable temporary file would have
        for name in ["PROJECT.json.tmp", "beckwell.json.tmp", "PROJECT.md.tmp"] {
            std::os::unix::fs::symlink(&secret, directory.join(name)).unwrap();
        }
        update_summary(&root.0, &info.project, update("a"), None, NOW).unwrap();
        assert_eq!(std::fs::read_to_string(&secret).unwrap(), "secret cookie");

        let summary = directory.join(SUMMARY_FILE);
        std::fs::remove_file(&summary).unwrap();
        std::os::unix::fs::symlink(&secret, &summary).unwrap();
        assert!(find(&root.0, "cookie").is_empty());
        assert!(update_summary(&root.0, &info.project, update("b"), None, NOW).is_err());

        std::os::unix::fs::symlink(&root.0, directory.join(SUBAGENTS_DIR)).unwrap();
        add_subagent(&root.0, &info.project, subagent("/tmp"), NOW).unwrap();
        assert!(save_report(&root.0, &info.project, 1, turn("a"), NOW).is_err());

        std::fs::remove_file(directory.join(RECORD_FILE)).unwrap();
        std::os::unix::fs::symlink(&secret, directory.join(RECORD_FILE)).unwrap();
        assert!(project_dir(&root.0, &info.project).is_err());
        assert_eq!(std::fs::read_to_string(&secret).unwrap(), "secret cookie");
    }

    #[cfg(unix)]
    #[test]
    fn a_fifo_does_not_block_reading() {
        let root = Root::new("fifo");
        std::fs::create_dir_all(&root.0).unwrap();
        let path = root.0.join("fifo");
        let name = std::ffi::CString::new(path.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        assert!(read_plain(&path).is_err());
    }

    fn subagent(cwd: &str) -> NewSubagent {
        NewSubagent { agent: crate::target::Agent::Codex, title: "Fix\nit".into(), cwd: cwd.into(), read_only: false }
    }

    fn turn(text: &str) -> TurnReport {
        TurnReport { outcome: "finished".into(), text: text.into(), session_id: Some("t-1".into()), key: None }
    }

    #[test]
    fn subagents_are_numbered_and_every_turn_keeps_its_own_report() {
        let root = Root::new("subagents");
        let info = create(&root.0, "x", "X", None, NOW).unwrap();
        assert_eq!(add_subagent(&root.0, &info.project, subagent("/a"), NOW).unwrap().id, 1);
        let second = add_subagent(&root.0, &info.project, subagent("/b"), NOW).unwrap();
        assert_eq!((second.id, second.agent.as_str(), second.title.as_str()), (2, "codex", "Fix it"));
        assert!(read_subagent(&root.0, &info.project, 2).unwrap().report.is_none());

        let first_path = save_report(&root.0, &info.project, 2, turn("first answer"), NOW).unwrap();
        save_report(&root.0, &info.project, 2, TurnReport { session_id: None, ..turn("second answer") }, LATER).unwrap();

        let read = read_subagent(&root.0, &info.project, 2).unwrap();
        assert!(read.report.unwrap().contains("second answer"));
        assert!(std::fs::read_to_string(first_path).unwrap().contains("first answer"));
        assert_eq!((read.record.turns, read.record.session_id.as_deref()), (2, Some("t-1")));
        assert!(save_report(&root.0, &info.project, 9, turn("a"), NOW).is_err());

        // The same report sent again is saved once
        let again = || TurnReport { key: Some("k-1".into()), ..turn("third") };
        let path = save_report(&root.0, &info.project, 2, again(), LATER).unwrap();
        assert_eq!(save_report(&root.0, &info.project, 2, again(), LATER).unwrap(), path);
        assert_eq!(read_subagent(&root.0, &info.project, 2).unwrap().record.turns, 3);
    }

    #[test]
    fn workplace_finds_the_git_working_tree_and_keeps_linked_worktrees_apart() {
        let root = Root::new("workplace");
        let info = create(&root.0, "x", "X", None, NOW).unwrap();
        let base = root.0.canonicalize().unwrap();
        let repository = base.join("repo");
        let worktree = repository.join("trees/one");
        std::fs::create_dir_all(repository.join("src")).unwrap();
        std::fs::create_dir_all(repository.join(".git")).unwrap();
        std::fs::create_dir_all(&worktree).unwrap();
        std::fs::write(worktree.join(".git"), "gitdir: x").unwrap();
        let tree = |cwd: &Path| workplace(&root.0, &info.project, Some(cwd.to_str().unwrap())).map(|(_, tree)| tree);

        assert_eq!(tree(&repository.join("src")).unwrap(), repository);
        assert_eq!(tree(&worktree).unwrap(), worktree);
        assert_eq!(workplace(&root.0, &info.project, None).unwrap().0, base.join(&info.project));
        assert!(tree(Path::new("src")).is_err());
        assert!(tree(&base.join("missing")).is_err());
        let home = dirs::home_dir().unwrap();
        for wide in [home.ancestors().last().unwrap(), home.parent().unwrap(), &home] {
            assert!(tree(wide).unwrap_err().contains("too wide"), "{}", wide.display());
        }
        assert!(workplace(&root.0, "20261231-missing", None).is_err());
        #[cfg(target_os = "macos")]
        {
            let alias = |path: &Path| Path::new(DATA_VOLUME).join(path.strip_prefix("/").unwrap());
            assert!(tree(Path::new(DATA_VOLUME)).is_err());
            assert!(tree(&alias(&home)).unwrap_err().contains("too wide"));
            assert_eq!(tree(&alias(&repository)).unwrap(), repository);
        }
    }

    fn index(root: &Root, machine: &str) -> Index {
        std::fs::create_dir_all(&root.0).unwrap();
        Index { root: root.0.join("index"), machine: machine.into() }
    }

    #[test]
    fn a_project_of_another_machine_is_found_with_its_machine_and_session() {
        // Arrange: two machines sharing one index
        let shared = Root::new("index-shared");
        let (there, here) = (Root::new("index-there"), Root::new("index-here"));
        let (there_index, here_index) = (index(&shared, "desk-mac"), index(&shared, "travel-mac"));
        let info = create(&there.0, "wiki", "Move: the wiki", session("s-1"), NOW).unwrap();
        update_summary(&there.0, &info.project, update("Export from Confluence\n---\nmore"), None, LATER).unwrap();
        there_index.write(Path::new(&info.path), &info.project).unwrap();
        let own = create(&here.0, "wiki notes", "Wiki notes", None, NOW).unwrap();
        here_index.write(Path::new(&own.path), &own.project).unwrap();

        // Act
        let result = search(&here.0, Some(&here_index), "confluence wiki").unwrap();

        // Assert: its own project comes from the folder, not a second time from the index
        assert_eq!(result.matches.len(), 2);
        let other = &result.matches[0];
        assert_eq!((other.machine.as_str(), other.on_this_machine, other.title.as_str()), ("desk-mac", false, "Move: the wiki"));
        assert_eq!(other.sessions[0].session_id, "s-1");
        assert!(other.snippet.contains("more"));
        assert!(result.matches[1].on_this_machine);
        assert!(result.incomplete.is_none());
    }

    #[test]
    fn an_unreadable_index_file_is_told_and_does_not_hide_the_others() {
        let root = Root::new("index-broken");
        let shared = index(&root, "here");
        std::fs::create_dir_all(shared.root.join("there")).unwrap();
        std::fs::write(shared.root.join("there/20261231-x.md"), "no header").unwrap();
        let result = search(&root.0, Some(&shared), "").unwrap();
        assert!(result.matches.is_empty());
        assert!(result.incomplete.unwrap().starts_with("1 of 1"));
    }

    #[test]
    fn the_index_does_not_make_the_folder_above_it() {
        let root = Root::new("index-parent");
        let info = create(&root.0, "x", "X", None, NOW).unwrap();
        let shared = Index { root: root.0.join("missing/index"), machine: "here".into() };
        assert!(shared.write(Path::new(&info.path), &info.project).is_err());
        assert!(!root.0.join("missing").exists());
    }

    #[cfg(unix)]
    #[test]
    fn the_index_is_not_written_through_a_linked_machine_folder() {
        let root = Root::new("index-link");
        let info = create(&root.0, "x", "X", None, NOW).unwrap();
        let shared = index(&root, "here");
        let elsewhere = root.0.join("elsewhere");
        std::fs::create_dir_all(&elsewhere).unwrap();
        std::fs::create_dir_all(&shared.root).unwrap();
        std::os::unix::fs::symlink(&elsewhere, shared.root.join("here")).unwrap();
        assert!(shared.write(Path::new(&info.path), &info.project).is_err());
        assert_eq!(std::fs::read_dir(&elsewhere).unwrap().count(), 0);
    }

    #[test]
    fn catch_up_writes_projects_from_before_the_index_and_later_edits() {
        let root = Root::new("index-catch-up");
        let info = create(&root.0, "x", "X", None, NOW).unwrap();
        let shared = index(&root, "here");
        shared.catch_up(&root.0);
        let file = shared.file(&info.project);
        assert!(std::fs::read_to_string(&file).unwrap().contains("title: X"));

        let old = std::time::SystemTime::now() - Duration::from_secs(3600);
        std::fs::File::options().write(true).open(&file).unwrap().set_modified(old).unwrap();
        std::fs::write(Path::new(&info.path).join(SUMMARY_FILE), "edited by hand").unwrap();
        shared.catch_up(&root.0);
        assert!(std::fs::read_to_string(&file).unwrap().contains("edited by hand"));
    }

    #[test]
    fn machine_name_is_usable_as_a_folder_name() {
        let name = machine_name();
        assert!(!name.is_empty() && !name.contains(['/', '.', ' ']), "{name}");
    }

    #[test]
    fn the_explorer_lists_projects_then_their_folders_and_files() {
        let root = Root::new("explorer");
        let info = create(&root.0, "x", "X", None, NOW).unwrap();
        let later = create(&root.0, "y", "Y", None, LATER).unwrap();
        std::fs::create_dir(Path::new(&info.path).join("out")).unwrap();
        std::fs::write(Path::new(&info.path).join("out/a.csv"), "1,2").unwrap();
        let names = |path: &str| list_files(&projects(&root), path).unwrap().into_iter().map(|e| e.name).collect::<Vec<_>>();

        assert_eq!(names(""), [later.project, info.project.clone()]);
        assert_eq!(names(&info.project), ["out", "beckwell.json", "PROJECT.md"]);
        let files = list_files(&projects(&root), &format!("{}/out", info.project)).unwrap();
        assert_eq!((files[0].name.as_str(), files[0].size, files[0].directory), ("a.csv", 3, false));
    }

    #[test]
    fn the_explorer_shows_any_folder_and_stays_inside_it() {
        let root = Root::new("explorer-folder");
        let folder = root.0.join("work");
        std::fs::create_dir_all(folder.join("src/lib")).unwrap();
        std::fs::write(folder.join("README.md"), "one").unwrap();
        std::fs::write(root.0.join("outside.md"), "secret").unwrap();
        let base = Base::Folder(folder.clone());
        let names = |path: &str| list_files(&base, path).unwrap().into_iter().map(|e| e.name).collect::<Vec<_>>();

        assert_eq!(names(""), ["src", "README.md"]);
        assert_eq!(names("src"), ["lib"]);
        assert_eq!(explorer_path(&base, "src/lib").unwrap(), folder.join("src").join("lib"));
        for path in ["../outside.md", "..", "/", "src//lib", "src/", "src/../../outside.md"] {
            assert!(explorer_path(&base, path).is_err(), "{path}");
        }
        write_file(&base, "README.md", "two", "one").unwrap();
        assert_eq!(std::fs::read_to_string(folder.join("README.md")).unwrap(), "two");
        assert!(write_file(&base, "../outside.md", "x", "secret").is_err());
    }

    #[test]
    fn the_explorer_stays_inside_the_projects() {
        let root = Root::new("explorer-paths");
        let project = create(&root.0, "x", "X", None, NOW).unwrap().project;
        std::fs::write(root.0.join("outside"), "secret").unwrap();
        for path in [format!("{project}/../outside"), format!("{project}//PROJECT.md"), format!("{project}/."), "outside".into(), "..".into(), "/etc/hosts".into()] {
            assert!(explorer_path(&projects(&root), &path).is_err(), "{path}");
        }
        assert!(explorer_path(&projects(&root), &format!("{project}/PROJECT.md")).is_ok());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&root.0, root.0.join(&project).join("link")).unwrap();
            assert!(explorer_path(&projects(&root), &format!("{project}/link/outside")).is_err());
            assert!(!list_files(&projects(&root), &project).unwrap().iter().any(|e| e.name == "link"));
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_file_that_can_run_or_names_its_own_app_is_not_opened() {
        use std::os::unix::fs::PermissionsExt;
        let root = Root::new("open");
        std::fs::create_dir_all(&root.0).unwrap();
        let path = root.0.join("a.txt");
        std::fs::write(&path, "a").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(!chooses_its_own_app(&path));
        #[cfg(target_os = "macos")]
        {
            let name = std::ffi::CString::new(path.to_str().unwrap()).unwrap();
            let attribute = c"com.apple.LaunchServices.OpenWith";
            assert_eq!(unsafe { libc::setxattr(name.as_ptr(), attribute.as_ptr(), b"x".as_ptr().cast(), 1, 0, 0) }, 0);
            assert!(chooses_its_own_app(&path));
            assert_eq!(unsafe { libc::removexattr(name.as_ptr(), attribute.as_ptr(), 0) }, 0);
        }
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(chooses_its_own_app(&path));
        assert!(chooses_its_own_app(&root.0.join("missing")));
    }

    #[test]
    fn programs_are_not_opened_from_the_explorer() {
        assert!(is_openable(Path::new("a/report.PDF")));
        for name in ["run.command", "x.app", "x.sh", "x.html", "x.svg", "x.exe", "none"] {
            assert!(!is_openable(Path::new(name)), "{name}");
        }
    }

    #[test]
    fn config_accepts_only_absolute_or_home_paths() {
        let read = |yaml: &str| serde_yaml::from_str::<ProjectsConfig>(yaml);
        let absolute = if cfg!(windows) { "C:/p" } else { "/tmp/p" };
        assert_eq!(read(&format!("dir: {absolute}")).unwrap().root(), PathBuf::from(absolute));
        assert!(read("dir: ~/p").unwrap().root().is_absolute());
        assert_eq!(read("dir: ''").unwrap(), ProjectsConfig::default());
        assert!(ProjectsConfig::default().root().ends_with("beckwell-projects"));
        assert!(read("dir: projects").is_err());
        assert!(read("folder: /tmp").is_err());
        assert_eq!(read("maxSubagents: 2").unwrap().max_subagents, Some(2));
        assert!(read("maxSubagents: 0").is_err());
        assert!(read("indexDir: here").is_err());
        assert!(ProjectsConfig::default().index().is_none());
        assert_eq!(read("maxSubagents: 2").unwrap().confirm_subagents, ConfirmPolicy::NewFolder);
        assert_eq!(read("confirmSubagents: always").unwrap().confirm_subagents, ConfirmPolicy::Always);
        assert!(read("confirmSubagents: sometimes").is_err());
    }
}
