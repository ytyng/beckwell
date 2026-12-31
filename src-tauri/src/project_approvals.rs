//! The working folders the user has allowed the sub-agents of a session to use for a project
//! (`projects.confirmSubagents`).
//!
//! They are kept next to config.yaml, not in the projects folder: the agents can write there, and would
//! be able to allow a folder themselves. Folders are compared by their real paths, exactly: neither a
//! symlink nor a folder inside an allowed one is allowed by it.
//!
//! The project's name comes from the agent, so on its own it would let any session use what was allowed
//! for another project. The session's ID comes from the app, and stays the same when it is resumed.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

const FILE_NAME: &str = "project-approvals.json";
const MAX_APPROVALS: usize = 2000;

static LOCK: Mutex<()> = Mutex::new(());

/// When the user is asked before a sub-agent starts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ConfirmPolicy {
    /// The first time a project uses a working folder
    #[default]
    NewFolder,
    Always,
    Never,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Approval {
    // The name of the connection target ("local" for this machine)
    target: String,
    // The main session the user answered in
    session: String,
    // The real path of the project folder on that target
    project: String,
    cwd: String,
    // Whether changing files was allowed. Allowing a read-only task does not allow this
    write: bool,
}

impl Approval {
    fn is_for(&self, request: Request) -> bool {
        self.target == request.target && self.session == request.session && self.project == request.project && self.cwd == request.cwd
    }
}

/// What is asked about: `write` is whether the sub-agent may change files.
#[derive(Debug, Clone, Copy)]
pub struct Request<'a> {
    pub target: &'a str,
    pub session: &'a str,
    pub project: &'a str,
    pub cwd: &'a str,
    pub write: bool,
}

pub struct Approvals {
    path: PathBuf,
}

impl Approvals {
    /// `root` is the local projects root. A record inside it could be written by the agents, so it is refused.
    pub fn open(root: Option<&Path>) -> Result<Self, String> {
        let path = crate::config_path().ok_or("Could not find the home directory")?.with_file_name(FILE_NAME);
        Self::at(path, root)
    }

    fn at(path: PathBuf, root: Option<&Path>) -> Result<Self, String> {
        let real = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        if let (Some(root), Some(directory)) = (root, path.parent()) {
            if real(directory).starts_with(real(root)) {
                return Err("The configuration folder is inside the projects folder, so allowed folders cannot be kept safely. Move one of them".into());
            }
        }
        Ok(Self { path })
    }

    // A file that cannot be read allows nothing, so the user is asked again
    fn load(&self) -> Vec<Approval> {
        std::fs::read_to_string(&self.path).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
    }

    pub fn allows(&self, request: Request) -> bool {
        !request.session.is_empty() && self.load().iter().any(|a| a.is_for(request) && (a.write || !request.write))
    }

    pub fn allow(&self, request: Request) -> Result<(), String> {
        let _lock = LOCK.lock().unwrap_or_else(|p| p.into_inner());
        // Without a session there is nothing to remember it for
        if request.session.is_empty() || self.allows(request) {
            return Ok(());
        }
        let mut approvals = self.load();
        approvals.retain(|a| !a.is_for(request));
        // Sessions come and go, so the oldest are dropped
        let old = approvals.len().saturating_sub(MAX_APPROVALS - 1);
        approvals.drain(..old);
        approvals.push(Approval { target: request.target.into(), session: request.session.into(), project: request.project.into(), cwd: request.cwd.into(), write: request.write });
        let text = serde_json::to_string_pretty(&approvals).map_err(|e| e.to_string())?;
        if let Some(directory) = self.path.parent() {
            std::fs::create_dir_all(directory).map_err(|e| format!("Failed to create {}: {e}", directory.display()))?;
        }
        crate::settings::write_file_atomically(&self.path, &text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn directory(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("beckwell-approvals-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    const BASE: Request = Request { target: "local", session: "s-1", project: "/p/a", cwd: "/repo", write: false };

    #[test]
    fn an_approval_covers_only_the_same_target_session_project_and_folder() {
        let directory = directory("scope");
        let approvals = Approvals::at(directory.join(FILE_NAME), None).unwrap();
        assert!(!approvals.allows(BASE));
        approvals.allow(BASE).unwrap();

        assert!(approvals.allows(BASE));
        for other in [
            Request { target: "server", ..BASE },
            // Another session naming this project
            Request { session: "s-2", ..BASE },
            Request { session: "", ..BASE },
            Request { project: "/p/b", ..BASE },
            Request { cwd: "/repo/sub", ..BASE },
            Request { cwd: "/", ..BASE },
            Request { write: true, ..BASE },
        ] {
            assert!(!approvals.allows(other), "{other:?}");
        }
        approvals.allow(Request { write: true, ..BASE }).unwrap();
        // A later read-only approval does not take the wider one back
        approvals.allow(BASE).unwrap();
        assert!(approvals.allows(Request { write: true, ..BASE }));
        assert_eq!(approvals.load().len(), 1);
        approvals.allow(Request { session: "", ..BASE }).unwrap();
        assert_eq!(approvals.load().len(), 1);
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_broken_record_allows_nothing() {
        let directory = directory("broken");
        let path = directory.join(FILE_NAME);
        std::fs::write(&path, "[{\"target\": \"local\"").unwrap();
        assert!(!Approvals::at(path, None).unwrap().allows(BASE));
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn the_record_is_not_kept_where_agents_can_write() {
        let root = directory("root");
        std::fs::create_dir_all(root.join("config")).unwrap();
        assert!(Approvals::at(root.join("config").join(FILE_NAME), Some(&root)).is_err());
        assert!(Approvals::at(root.join(FILE_NAME), Some(&root.join("config"))).is_ok());
        std::fs::remove_dir_all(root).unwrap();
    }
}
