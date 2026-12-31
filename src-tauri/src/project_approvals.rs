//! The working folders the user has allowed sub-agents of a project to use (`projects.confirmSubagents`).
//!
//! They are kept next to config.yaml, not in the projects folder: the agents can write there, and would
//! be able to allow a folder themselves. Folders are compared by their real paths, exactly: neither a
//! symlink nor a folder inside an allowed one is allowed by it.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

const FILE_NAME: &str = "project-approvals.json";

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
    // The real path of the project folder on that target
    project: String,
    cwd: String,
    // Whether changing files was allowed. Allowing a read-only task does not allow this
    write: bool,
}

/// What is asked about: `write` is whether the sub-agent may change files.
#[derive(Debug, Clone, Copy)]
pub struct Request<'a> {
    pub target: &'a str,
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
        self.load().iter().any(|a| a.target == request.target && a.project == request.project && a.cwd == request.cwd && (a.write || !request.write))
    }

    pub fn allow(&self, request: Request) -> Result<(), String> {
        let _lock = LOCK.lock().unwrap_or_else(|p| p.into_inner());
        if self.allows(request) {
            return Ok(());
        }
        let mut approvals = self.load();
        let same = |a: &Approval| a.target == request.target && a.project == request.project && a.cwd == request.cwd;
        approvals.retain(|a| !same(a));
        approvals.push(Approval { target: request.target.into(), project: request.project.into(), cwd: request.cwd.into(), write: request.write });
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

    const BASE: Request = Request { target: "local", project: "/p/a", cwd: "/repo", write: false };

    #[test]
    fn an_approval_covers_only_the_same_target_project_and_folder() {
        let directory = directory("scope");
        let approvals = Approvals::at(directory.join(FILE_NAME), None).unwrap();
        assert!(!approvals.allows(BASE));
        approvals.allow(BASE).unwrap();

        assert!(approvals.allows(BASE));
        for other in [
            Request { target: "server", ..BASE },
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
