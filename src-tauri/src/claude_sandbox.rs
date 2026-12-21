// Reads and writes Claude Code's sandbox setting (sandbox.enabled in the settings files). It reads
// local files directly, so only local targets are covered
//
// How the value is decided follows Claude Code itself (the effective value can be checked with
// `claude sandbox status`).
// Claude Code layers settings key by key, so looking from strongest down, the value is from the
// first file that has sandbox.enabled:
//   1. .claude/settings.local.json at the repository root
//   2. .claude/settings.local.json in the working directory (the directory claude was started in)
//   3. .claude/settings.json in the working directory
//   4. ~/.claude/settings.json
// Directories between the root and the working directory, and .claude/settings.json at the root,
// are not read. Toggling with `/sandbox` writes to 1. Managed settings and `--settings` are not
// considered
use std::path::{Path, PathBuf};

const LOCAL_SETTINGS: &str = ".claude/settings.local.json";
const PROJECT_SETTINGS: &str = ".claude/settings.json";

const SETTINGS_MAX_BYTES: u64 = 16 * 1024 * 1024;
const GIT_METADATA_MAX_BYTES: u64 = 64 * 1024;

// Reads a regular file up to max_bytes. Anything else (FIFO, directory, file too large) is None.
// Used to read paths inside the repository every time the screen is shown. Opening a FIFO normally
// blocks until a writer arrives, so open it without waiting and then check the file type of the
// opened handle. Symlinks are followed (Claude Code also reads settings through symlinks)
fn read_regular_file(path: &Path, max_bytes: u64) -> Option<String> {
    use std::io::Read;

    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NONBLOCK);
    }
    let file = options.open(path).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut content = String::new();
    file.take(max_bytes + 1).read_to_string(&mut content).ok()?;
    (content.len() as u64 <= max_bytes).then_some(content)
}

// None when the file is missing, can't be read as JSON, or has no key
fn read_enabled(path: &Path) -> Option<bool> {
    let content = read_regular_file(path, SETTINGS_MAX_BYTES)?;
    let json: serde_json::Value = serde_json::from_str(&content).ok()?;
    json.get("sandbox")?.get("enabled")?.as_bool()
}

// Reads a `.git` file or a worktree's administrative files
fn read_git_metadata(path: &Path) -> Option<String> {
    read_regular_file(path, GIT_METADATA_MAX_BYTES)
}

// Where a `.git` file points
enum GitFile {
    // A linked worktree. The value is the root of the main repository
    Worktree(PathBuf),
    // A linked worktree of a bare repository. The main side has no working tree
    BareWorktree,
    // Anything else (a submodule, a link whose target is not genuine, and so on)
    Other,
}

// Checks whether a `.git` file belongs to a linked worktree. A submodule's `.git` file has no
// commondir at its target, so it becomes Other.
//
// As in Claude Code, it is treated as a worktree only when the link is genuine: the administrative
// directory is directly under <common directory>/worktrees/, and its gitdir points back to the
// worktree's `.git`. Without this check, merely placing a `.git` file could make us read and write
// another repository's settings
fn inspect_git_file(dot_git_file: &Path) -> GitFile {
    let inspect = || {
        let content = read_git_metadata(dot_git_file)?;
        let gitdir = content.lines().find_map(|line| line.strip_prefix("gitdir:"))?.trim();
        let admin_directory = dot_git_file.parent()?.join(gitdir).canonicalize().ok()?;
        let commondir = read_git_metadata(&admin_directory.join("commondir"))?;
        let common = admin_directory.join(commondir.trim()).canonicalize().ok()?;
        if admin_directory.parent()? != common.join("worktrees") {
            return None;
        }
        let backlink = read_git_metadata(&admin_directory.join("gitdir"))?;
        let backlink = admin_directory.join(backlink.trim()).canonicalize().ok()?;
        if backlink != dot_git_file.canonicalize().ok()? {
            return None;
        }
        Some(match common.file_name() {
            Some(name) if name == ".git" => common.parent().map_or(GitFile::Other, |main| GitFile::Worktree(main.to_path_buf())),
            _ => GitFile::BareWorktree,
        })
    };
    inspect().unwrap_or(GitFile::Other)
}

// Walking up from the working directory, the first directory that has `.git`. `.git` may be a file
// (submodule / worktree). A worktree is mapped to the main repository. For a worktree of a bare
// repository, the main side has no root, so the working directory itself is used (same as Claude
// Code; not the worktree's root). When `.git` is a symlink it is not mapped (same as Claude Code;
// following it would let anyone point at another repository just by placing a link to that
// repository's worktree `.git`)
fn repository_root(directory: &Path) -> Option<PathBuf> {
    directory.ancestors().find_map(|d| {
        let dot_git = d.join(".git");
        let metadata = std::fs::symlink_metadata(&dot_git).ok()?;
        if !metadata.is_file() {
            return Some(d.to_path_buf());
        }
        Some(match inspect_git_file(&dot_git) {
            GitFile::Worktree(main) => main,
            GitFile::BareWorktree => directory.to_path_buf(),
            GitFile::Other => d.to_path_buf(),
        })
    })
}

fn is_same_directory(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

// The working directory with symlinks resolved. Claude Code handles the directory it was started in
// by its real path, so walking up also follows the real parents (not the parents on the side where
// the symlink is placed)
fn physical(directory: &Path) -> PathBuf {
    directory.canonicalize().unwrap_or_else(|_| directory.to_path_buf())
}

// The directory where Claude Code places personal settings (.claude/settings.local.json).
// `/sandbox` writes here too. Inside a git repository, its root. Outside git management, and when
// the home directory itself is a repository root, the working directory. directory has gone through
// physical
fn local_settings_root(directory: &Path, home: &Path) -> PathBuf {
    match repository_root(directory) {
        Some(root) if !is_same_directory(&root, home) => root,
        _ => directory.to_path_buf(),
    }
}

// Whether the sandbox is enabled. Disabled if there is no value anywhere (Claude Code's default)
fn status(directory: &Path, home: &Path) -> bool {
    let directory = physical(directory);
    [
        local_settings_root(&directory, home).join(LOCAL_SETTINGS),
        directory.join(LOCAL_SETTINGS),
        directory.join(PROJECT_SETTINGS),
        home.join(PROJECT_SETTINGS),
    ]
    .iter()
    .find_map(|path| read_enabled(path))
    .unwrap_or(false)
}

static TEMPORARY_FILE_SEQUENCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

// Replaces path with content. To keep Claude Code from reading a half-written file, write under
// another name and then replace. The file under the other name is always newly created. Opening an
// existing path would follow a symlink placed there and overwrite another file.
//
// Permissions are inherited from the original file if there is one (kept at 0600, readable only by
// us, while writing). If there is none, they are the same as for a normally created file (following
// umask)
fn replace_file(path: &Path, content: &[u8]) -> std::io::Result<()> {
    use std::io::Write;

    let existing = match std::fs::metadata(path) {
        // rename only needs write permission on the directory, so even a file made read-only would
        // get replaced. Refuse it, the same as when writing directly
        Ok(metadata) if metadata.permissions().readonly() => {
            return Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "the file is read-only"));
        }
        Ok(metadata) => Some(metadata.permissions()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };

    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(
        ".tmp-{}-{}",
        std::process::id(),
        TEMPORARY_FILE_SEQUENCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let temporary = path.with_file_name(name);

    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(if existing.is_some() { 0o600 } else { 0o666 });
    }
    let mut file = options.open(&temporary)?;
    let result = file
        .write_all(content)
        .and_then(|_| match existing {
            Some(permissions) => file.set_permissions(permissions),
            None => Ok(()),
        })
        .and_then(|_| std::fs::rename(&temporary, path));
    if result.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    result
}

// Writes sandbox.enabled to the personal settings. Other keys are kept. The destination is 1 in how
// the value is decided (same as `/sandbox`). Writing to the working directory side (2) would lose
// to a value in 1. It also affects other sessions sharing the repository root (other
// subdirectories, worktrees).
//
// Nothing is written when `.claude` or the settings file is a symlink. If the link points outside
// the repository, we would think we were toggling the sandbox for this directory while rewriting
// settings somewhere else
fn set_enabled(directory: &Path, home: &Path, enabled: bool) -> Result<PathBuf, String> {
    let path = local_settings_root(&physical(directory), home).join(LOCAL_SETTINGS);
    let claude_directory = path.parent().ok_or_else(|| format!("{} has no parent directory", path.display()))?;
    std::fs::create_dir_all(claude_directory)
        .map_err(|e| format!("Failed to create {}: {}", claude_directory.display(), e))?;
    if !std::fs::symlink_metadata(claude_directory).is_ok_and(|metadata| metadata.is_dir()) {
        return Err(format!("Refusing to write: {} is a symlink", claude_directory.display()));
    }

    let mut json = match std::fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.is_file() => {
            let content = std::fs::read_to_string(&path)
                .map_err(|e| format!("Failed to read {}: {}", path.display(), e))?;
            serde_json::from_str(&content).map_err(|e| format!("Failed to parse {}: {}", path.display(), e))?
        }
        Ok(_) => return Err(format!("Refusing to write: {} is a symlink or not a regular file", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => serde_json::json!({}),
        Err(e) => return Err(format!("Failed to read {}: {}", path.display(), e)),
    };
    let sandbox = json
        .as_object_mut()
        .ok_or_else(|| format!("{} is not a JSON object", path.display()))?
        .entry("sandbox")
        .or_insert_with(|| serde_json::json!({}))
        .as_object_mut()
        .ok_or_else(|| format!("sandbox is not an object in {}", path.display()))?;
    sandbox.insert("enabled".to_string(), serde_json::Value::Bool(enabled));

    let output = serde_json::to_string_pretty(&json).map_err(|e| e.to_string())?;
    replace_file(&path, (output + "\n").as_bytes())
        .map_err(|e| format!("Failed to write {}: {}", path.display(), e))?;
    Ok(path)
}

// The working directory when the target is local. cwd is interpreted the same as in agent_start
fn local_project_directory(target: Option<String>, cwd: Option<String>) -> Result<Option<PathBuf>, String> {
    let (target, _config) = super::resolve_target(target.as_deref())?;
    // Claude Code's sandbox is a macOS and Linux feature that Windows doesn't have. Treat it as out
    // of scope, like remote
    if !target.is_local() || cfg!(windows) {
        return Ok(None);
    }
    Ok(crate::agent_process::resolve_cwd(&target, cwd)?.map(PathBuf::from))
}

// Whether the sandbox is enabled. None for a remote target (its settings files can't be read from
// here)
#[tauri::command]
pub async fn claude_sandbox_status(target: Option<String>, cwd: Option<String>) -> Result<Option<bool>, String> {
    let Some(project_directory) = local_project_directory(target, cwd)? else {
        return Ok(None);
    };
    let home = dirs::home_dir().ok_or("Could not determine the home directory")?;
    Ok(Some(status(&project_directory, &home)))
}

// Enables / disables the sandbox for that working directory (it also affects other sessions in the
// same repository). An already running claude may not pick it up until it is restarted
#[tauri::command]
pub async fn claude_sandbox_set(target: Option<String>, cwd: Option<String>, enabled: bool) -> Result<(), String> {
    let project_directory = local_project_directory(target, cwd)?
        .ok_or("The sandbox setting can only be changed on the local target")?;
    let home = dirs::home_dir().ok_or("Could not determine the home directory")?;
    set_enabled(&project_directory, &home, enabled).map(|_| ())
}

// These tests use sh scripts and Unix files (symlinks, FIFOs, permissions), so they run only on
// Unix
#[cfg(all(test, unix))]
mod tests {
    use super::*;

    // project is a directory outside git management. git_init makes any directory a repository root
    fn fixture(name: &str) -> (PathBuf, PathBuf) {
        let root = std::env::temp_dir().join(format!("beckwell-sandbox-{}-{}", name, std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let root = root.canonicalize().unwrap();
        let project = root.join("project");
        let home = root.join("home");
        std::fs::create_dir_all(project.join(".claude")).unwrap();
        std::fs::create_dir_all(home.join(".claude")).unwrap();
        (project, home)
    }

    fn write_enabled(path: PathBuf, enabled: bool) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, format!("{{\"sandbox\":{{\"enabled\":{}}}}}", enabled)).unwrap();
    }

    fn git_init(directory: &Path) {
        std::fs::create_dir_all(directory.join(".git")).unwrap();
    }

    // Create the same links `git worktree add` makes: the worktree's `.git` file, the
    // administrative directory on the main side, its commondir, and the gitdir pointing back to the
    // worktree
    fn link_worktree(main: &Path, worktree: &Path) {
        let admin = main.join(".git/worktrees/wt");
        std::fs::create_dir_all(&admin).unwrap();
        std::fs::create_dir_all(worktree).unwrap();
        std::fs::write(admin.join("commondir"), "../..\n").unwrap();
        std::fs::write(admin.join("gitdir"), format!("{}\n", worktree.join(".git").display())).unwrap();
        std::fs::write(worktree.join(".git"), format!("gitdir: {}\n", admin.display())).unwrap();
    }

    #[test]
    fn status_prefers_local_then_project_then_user_settings() {
        // Arrange
        let (project, home) = fixture("precedence");

        // Act & Assert
        assert!(!status(&project, &home));

        write_enabled(home.join(PROJECT_SETTINGS), true);
        assert!(status(&project, &home));

        write_enabled(project.join(PROJECT_SETTINGS), false);
        assert!(!status(&project, &home));

        write_enabled(project.join(LOCAL_SETTINGS), true);
        assert!(status(&project, &home));
    }

    #[test]
    fn repository_root_local_settings_win_over_the_working_directory() {
        // Arrange
        let (project, home) = fixture("root-wins");
        git_init(&project);
        let subdirectory = project.join("rust");
        write_enabled(home.join(PROJECT_SETTINGS), true);
        write_enabled(project.join(LOCAL_SETTINGS), false);
        write_enabled(subdirectory.join(LOCAL_SETTINGS), true);

        // Act
        let root_disabled = status(&subdirectory, &home);
        write_enabled(project.join(LOCAL_SETTINGS), true);
        write_enabled(subdirectory.join(LOCAL_SETTINGS), false);
        let root_enabled = status(&subdirectory, &home);

        // Assert
        assert!(!root_disabled);
        assert!(root_enabled);
    }

    #[test]
    fn working_directory_settings_are_used_when_the_root_has_no_value() {
        // Arrange
        let (project, home) = fixture("root-without-value");
        git_init(&project);
        let subdirectory = project.join("a");
        write_enabled(home.join(PROJECT_SETTINGS), true);
        std::fs::write(project.join(LOCAL_SETTINGS), "{\"permissions\":{}}").unwrap();
        write_enabled(subdirectory.join(PROJECT_SETTINGS), false);

        // Act
        let from_project_settings = status(&subdirectory, &home);
        write_enabled(subdirectory.join(LOCAL_SETTINGS), true);
        let from_local_settings = status(&subdirectory, &home);

        // Assert
        assert!(!from_project_settings);
        assert!(from_local_settings);
    }

    #[test]
    fn directories_claude_code_does_not_read_are_ignored() {
        // Arrange: none of these is read: between the root and the working directory, the root's
        // shared settings, above the repository
        let (project, home) = fixture("ignored");
        let repository = project.join("repository");
        git_init(&repository);
        let working_directory = repository.join("a/b/c/d/e/f");
        std::fs::create_dir_all(&working_directory).unwrap();
        write_enabled(home.join(PROJECT_SETTINGS), true);
        write_enabled(repository.join("a").join(LOCAL_SETTINGS), false);
        write_enabled(repository.join(PROJECT_SETTINGS), false);
        write_enabled(project.join(LOCAL_SETTINGS), false);

        // Act
        let result = status(&working_directory, &home);

        // Assert
        assert!(result);
    }

    #[test]
    fn repository_root_is_found_however_deep_the_working_directory_is() {
        // Arrange
        let (project, home) = fixture("deep");
        git_init(&project);
        let working_directory = project.join("a/b/c/d/e/f");
        std::fs::create_dir_all(&working_directory).unwrap();
        write_enabled(home.join(PROJECT_SETTINGS), true);
        write_enabled(project.join(LOCAL_SETTINGS), false);

        // Act
        let result = status(&working_directory, &home);

        // Assert
        assert!(!result);
    }

    #[test]
    fn parent_directories_are_ignored_outside_git() {
        // Arrange
        let (project, home) = fixture("no-git");
        let subdirectory = project.join("a");
        std::fs::create_dir_all(&subdirectory).unwrap();
        write_enabled(home.join(PROJECT_SETTINGS), true);
        write_enabled(project.join(LOCAL_SETTINGS), false);

        // Act
        let result = status(&subdirectory, &home);

        // Assert
        assert!(result);
    }

    #[test]
    fn symlinked_working_directory_is_resolved_before_looking_for_the_root() {
        // Arrange: a symlink placed outside git management points to a subdirectory of the
        // repository
        let (project, home) = fixture("symlinked-directory");
        let repository = project.join("repository");
        git_init(&repository);
        std::fs::create_dir_all(repository.join("sub")).unwrap();
        let link = project.join("link");
        std::os::unix::fs::symlink(repository.join("sub"), &link).unwrap();
        write_enabled(home.join(PROJECT_SETTINGS), true);
        write_enabled(repository.join(LOCAL_SETTINGS), false);

        // Act
        let before = status(&link, &home);
        write_enabled(repository.join(LOCAL_SETTINGS), true);
        let path = set_enabled(&link, &home, false).unwrap();

        // Assert
        assert!(!before);
        assert_eq!(path, repository.join(LOCAL_SETTINGS));
        assert!(!status(&link, &home));
    }

    #[test]
    fn worktree_uses_the_main_repository_settings() {
        // Arrange
        let (project, home) = fixture("worktree");
        let main = project.join("main");
        let worktree = project.join("wt");
        git_init(&main);
        link_worktree(&main, &worktree);
        write_enabled(home.join(PROJECT_SETTINGS), true);
        write_enabled(main.join(LOCAL_SETTINGS), false);
        write_enabled(worktree.join(LOCAL_SETTINGS), true);

        // Act
        let result = status(&worktree.join("sub"), &home);

        // Assert
        assert!(!result);
    }

    #[test]
    fn submodule_stops_at_its_own_root() {
        // Arrange
        let (project, home) = fixture("submodule");
        git_init(&project);
        let module = project.join("module");
        let working_directory = module.join("sub");
        std::fs::create_dir_all(project.join(".git/modules/module")).unwrap();
        std::fs::create_dir_all(&working_directory).unwrap();
        std::fs::write(module.join(".git"), "gitdir: ../.git/modules/module\n").unwrap();
        write_enabled(home.join(PROJECT_SETTINGS), true);
        write_enabled(project.join(LOCAL_SETTINGS), false);

        // Act: the outer repository is not looked at. The value at the submodule's root is stronger
        // than the working directory's value
        let outer_ignored = status(&working_directory, &home);
        write_enabled(module.join(LOCAL_SETTINGS), false);
        write_enabled(working_directory.join(LOCAL_SETTINGS), true);
        let module_root_wins = status(&working_directory, &home);

        // Assert
        assert!(outer_ignored);
        assert!(!module_root_wins);
    }

    #[test]
    fn bare_repository_worktree_uses_the_working_directory() {
        // Arrange: the common directory is not `.git` (bare). The main side has no root
        let (project, home) = fixture("bare");
        let bare = project.join("repo.git");
        let worktree = project.join("wt");
        let admin = bare.join("worktrees/wt");
        std::fs::create_dir_all(&admin).unwrap();
        std::fs::create_dir_all(worktree.join("sub")).unwrap();
        std::fs::write(admin.join("commondir"), "../..\n").unwrap();
        std::fs::write(admin.join("gitdir"), format!("{}\n", worktree.join(".git").display())).unwrap();
        std::fs::write(worktree.join(".git"), format!("gitdir: {}\n", admin.display())).unwrap();
        write_enabled(home.join(PROJECT_SETTINGS), true);
        write_enabled(worktree.join(LOCAL_SETTINGS), false);

        // Act
        let at_the_worktree_root = status(&worktree, &home);
        let in_a_subdirectory = status(&worktree.join("sub"), &home);
        let written = set_enabled(&worktree.join("sub"), &home, false).unwrap();

        // Assert
        assert!(!at_the_worktree_root);
        assert!(in_a_subdirectory);
        assert_eq!(written, worktree.join("sub").join(LOCAL_SETTINGS));
    }

    #[test]
    fn forged_worktree_links_are_not_followed() {
        // Arrange: the main side's local is false and the user's setting is true. Following a fake
        // link gives false
        let (project, home) = fixture("forged");
        let main = project.join("main");
        let worktree = project.join("wt");
        git_init(&main);
        link_worktree(&main, &worktree);
        write_enabled(home.join(PROJECT_SETTINGS), true);
        write_enabled(main.join(LOCAL_SETTINGS), false);

        // Copy a genuine worktree's `.git` file into an unrelated directory (the back-pointer
        // doesn't match)
        let copied = project.join("copied");
        std::fs::create_dir_all(&copied).unwrap();
        std::fs::copy(worktree.join(".git"), copied.join(".git")).unwrap();

        // Place a symlink to a genuine worktree's `.git` file
        let linked = project.join("linked");
        std::fs::create_dir_all(&linked).unwrap();
        std::os::unix::fs::symlink(worktree.join(".git"), linked.join(".git")).unwrap();

        // Outside the main repository, create an administrative directory with a matching commondir
        // and back-pointer
        let outside = project.join("outside");
        let admin = project.join("attacker/admin");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::create_dir_all(&admin).unwrap();
        std::fs::write(admin.join("commondir"), format!("{}\n", main.join(".git").display())).unwrap();
        std::fs::write(admin.join("gitdir"), format!("{}\n", outside.join(".git").display())).unwrap();
        std::fs::write(outside.join(".git"), format!("gitdir: {}\n", admin.display())).unwrap();

        // Act
        let genuine = status(&worktree, &home);
        let from_copied = status(&copied, &home);
        let from_linked = status(&linked, &home);
        let from_outside = status(&outside, &home);
        let written = set_enabled(&copied, &home, false).unwrap();

        // Assert
        assert!(!genuine);
        assert!(from_copied);
        assert!(from_linked);
        assert!(from_outside);
        assert_eq!(written, copied.join(LOCAL_SETTINGS));
    }

    #[test]
    fn home_as_the_repository_root_is_not_used_for_subdirectories() {
        // Arrange
        let (_project, home) = fixture("home-repository");
        git_init(&home);
        let subdirectory = home.join("work");
        std::fs::create_dir_all(&subdirectory).unwrap();
        write_enabled(home.join(PROJECT_SETTINGS), true);
        write_enabled(home.join(LOCAL_SETTINGS), false);

        // Act
        let in_subdirectory = status(&subdirectory, &home);
        let in_home = status(&home, &home);

        // Assert
        assert!(in_subdirectory);
        assert!(!in_home);
    }

    #[test]
    fn disable_from_a_subdirectory_writes_to_the_repository_root() {
        // Arrange: both the root and the working directory are enabled. Writing to the working
        // directory side still loses to the root's value
        let (project, home) = fixture("disable-root");
        git_init(&project);
        let subdirectory = project.join("a/b");
        write_enabled(project.join(LOCAL_SETTINGS), true);
        write_enabled(subdirectory.join(LOCAL_SETTINGS), true);

        // Act
        let before = status(&subdirectory, &home);
        let path = set_enabled(&subdirectory, &home, false).unwrap();

        // Assert
        assert!(before);
        assert_eq!(path, project.join(LOCAL_SETTINGS));
        assert!(!status(&subdirectory, &home));
        assert_eq!(read_enabled(&subdirectory.join(LOCAL_SETTINGS)), Some(true));
    }

    #[test]
    fn disable_overrides_a_shared_setting_of_the_working_directory() {
        // Arrange
        let (project, home) = fixture("shared");
        git_init(&project);
        let subdirectory = project.join("a");
        std::fs::write(project.join(LOCAL_SETTINGS), "{\"permissions\":{}}").unwrap();
        write_enabled(subdirectory.join(PROJECT_SETTINGS), true);

        // Act
        let path = set_enabled(&subdirectory, &home, false).unwrap();

        // Assert
        assert_eq!(path, project.join(LOCAL_SETTINGS));
        assert!(!status(&subdirectory, &home));
        let json: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        assert_eq!(json, serde_json::json!({"permissions": {}, "sandbox": {"enabled": false}}));
        assert!(!subdirectory.join(LOCAL_SETTINGS).exists());
    }

    #[test]
    fn disable_from_a_worktree_writes_to_the_main_repository() {
        // Arrange
        let (project, home) = fixture("disable-worktree");
        let main = project.join("main");
        let worktree = project.join("wt");
        git_init(&main);
        link_worktree(&main, &worktree);
        write_enabled(home.join(PROJECT_SETTINGS), true);

        // Act
        let path = set_enabled(&worktree, &home, false).unwrap();

        // Assert
        assert_eq!(path, main.join(LOCAL_SETTINGS));
        assert!(!status(&worktree, &home));
        assert!(!worktree.join(".claude").exists());
    }

    #[test]
    fn status_skips_settings_without_the_key_or_with_broken_json() {
        // Arrange
        let (project, home) = fixture("skip");
        std::fs::write(project.join(LOCAL_SETTINGS), "{\"permissions\":{}}").unwrap();
        std::fs::write(project.join(PROJECT_SETTINGS), "{broken").unwrap();
        write_enabled(home.join(PROJECT_SETTINGS), true);

        // Act
        let result = status(&project, &home);

        // Assert
        assert!(result);
    }

    #[test]
    fn disable_keeps_other_settings() {
        // Arrange
        let (project, home) = fixture("disable");
        write_enabled(home.join(PROJECT_SETTINGS), true);
        std::fs::write(
            project.join(LOCAL_SETTINGS),
            "{\"permissions\":{\"allow\":[\"Bash(ls:*)\"]},\"sandbox\":{\"enabled\":true,\"allowUnsandboxedCommands\":false}}",
        )
        .unwrap();

        // Act
        let path = set_enabled(&project, &home, false).unwrap();

        // Assert
        let json: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "permissions": {"allow": ["Bash(ls:*)"]},
                "sandbox": {"enabled": false, "allowUnsandboxedCommands": false},
            })
        );
        assert!(!status(&project, &home));
    }

    #[test]
    fn enable_overrides_a_disabled_setting_and_keeps_other_keys() {
        // Arrange
        let (project, home) = fixture("enable");
        std::fs::write(project.join(LOCAL_SETTINGS), "{\"permissions\":{},\"sandbox\":{\"enabled\":false}}").unwrap();

        // Act
        let path = set_enabled(&project, &home, true).unwrap();

        // Assert
        let json: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        assert_eq!(json, serde_json::json!({"permissions": {}, "sandbox": {"enabled": true}}));
        assert!(status(&project, &home));
    }

    #[test]
    fn disable_creates_the_settings_file_and_directory() {
        // Arrange
        let (project, home) = fixture("create");
        std::fs::remove_dir_all(project.join(".claude")).unwrap();
        write_enabled(home.join(PROJECT_SETTINGS), true);

        // Act
        set_enabled(&project, &home, false).unwrap();

        // Assert
        assert_eq!(read_enabled(&project.join(LOCAL_SETTINGS)), Some(false));
        assert!(!status(&project, &home));
    }

    #[test]
    fn disable_does_not_overwrite_settings_it_cannot_parse() {
        // Arrange
        let (project, home) = fixture("broken");
        std::fs::write(project.join(LOCAL_SETTINGS), "{broken").unwrap();

        // Act
        let result = set_enabled(&project, &home, false);

        // Assert
        assert!(result.unwrap_err().starts_with("Failed to parse"));
        assert_eq!(std::fs::read_to_string(project.join(LOCAL_SETTINGS)).unwrap(), "{broken");
        assert_eq!(std::fs::read_dir(project.join(".claude")).unwrap().count(), 1);
    }

    #[test]
    fn disable_replaces_the_file_and_keeps_its_permissions() {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};

        // Arrange
        let (project, home) = fixture("replace");
        let file = project.join(LOCAL_SETTINGS);
        write_enabled(file.clone(), true);
        // Use a value different from both the 0600 used while writing and the default for a newly
        // created file
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o640)).unwrap();
        let inode_before = std::fs::metadata(&file).unwrap().ino();

        // Act
        set_enabled(&project, &home, false).unwrap();

        // Assert
        let metadata = std::fs::metadata(&file).unwrap();
        assert_ne!(metadata.ino(), inode_before, "the file must be replaced, not rewritten in place");
        assert_eq!(metadata.permissions().mode() & 0o777, 0o640);
        assert_eq!(std::fs::read_dir(project.join(".claude")).unwrap().count(), 1);
    }

    #[test]
    fn new_settings_file_gets_the_same_permissions_as_an_ordinary_new_file() {
        use std::os::unix::fs::PermissionsExt;

        // Arrange
        let (project, home) = fixture("new-permissions");
        let ordinary = project.join("ordinary");
        std::fs::write(&ordinary, "x").unwrap();

        // Act
        let path = set_enabled(&project, &home, false).unwrap();

        // Assert
        assert_eq!(
            std::fs::metadata(path).unwrap().permissions().mode() & 0o777,
            std::fs::metadata(ordinary).unwrap().permissions().mode() & 0o777
        );
    }

    #[test]
    fn disable_refuses_a_read_only_settings_file() {
        use std::os::unix::fs::PermissionsExt;

        // Arrange
        let (project, home) = fixture("read-only");
        let file = project.join(LOCAL_SETTINGS);
        write_enabled(file.clone(), true);
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o444)).unwrap();

        // Act
        let result = set_enabled(&project, &home, false);

        // Assert
        assert!(result.is_err());
        assert_eq!(read_enabled(&file), Some(true));
        assert_eq!(std::fs::read_dir(project.join(".claude")).unwrap().count(), 1);
    }

    #[test]
    fn status_skips_a_fifo_in_place_of_a_settings_file() {
        // Arrange: a FIFO where the settings file goes. Opening it normally blocks until a writer
        // arrives
        let (project, home) = fixture("fifo-settings");
        write_enabled(home.join(PROJECT_SETTINGS), true);
        let fifo = project.join(LOCAL_SETTINGS);
        let fifo_path = std::ffi::CString::new(fifo.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(fifo_path.as_ptr(), 0o600) }, 0);

        // Act
        let result = status(&project, &home);

        // Assert
        assert!(result);
    }

    #[test]
    fn disable_refuses_symlinked_settings() {
        // Arrange
        let (project, home) = fixture("symlinks");
        let outside = project.parent().unwrap().join("outside");
        write_enabled(outside.join("settings.local.json"), true);

        // The settings file is a symlink
        let file_link = project.join("file-link");
        std::fs::create_dir_all(file_link.join(".claude")).unwrap();
        std::os::unix::fs::symlink(outside.join("settings.local.json"), file_link.join(LOCAL_SETTINGS)).unwrap();

        // A symlink whose target doesn't exist yet
        let dangling = project.join("dangling");
        std::fs::create_dir_all(dangling.join(".claude")).unwrap();
        std::os::unix::fs::symlink(outside.join("missing.json"), dangling.join(LOCAL_SETTINGS)).unwrap();

        // `.claude` is a symlink
        let directory_link = project.join("directory-link");
        std::fs::create_dir_all(&directory_link).unwrap();
        std::os::unix::fs::symlink(&outside, directory_link.join(".claude")).unwrap();

        // Act
        let through_file = set_enabled(&file_link, &home, false);
        let through_dangling = set_enabled(&dangling, &home, false);
        let through_directory = set_enabled(&directory_link, &home, false);

        // Assert
        assert!(through_file.is_err());
        assert!(through_dangling.is_err());
        assert!(through_directory.is_err());
        assert_eq!(read_enabled(&outside.join("settings.local.json")), Some(true));
        assert!(!outside.join("missing.json").exists());
        assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 1);
    }

    #[test]
    fn replace_file_does_not_follow_a_symlink_planted_at_the_temporary_path() {
        // Arrange: plant, ahead of time, a symlink to another file at the next name to be used
        let (project, _home) = fixture("planted");
        let victim = project.join("victim.json");
        std::fs::write(&victim, "victim").unwrap();
        let target = project.join("data.json");
        let sequence = TEMPORARY_FILE_SEQUENCE.load(std::sync::atomic::Ordering::Relaxed);
        for n in sequence..sequence + 64 {
            let planted = target.with_file_name(format!("data.json.tmp-{}-{}", std::process::id(), n));
            std::os::unix::fs::symlink(&victim, planted).unwrap();
        }

        // Act: try only as many times as fit within the planted range, even if other tests advance
        // the counter in parallel
        let results: Vec<_> = (0..8).map(|_| replace_file(&target, b"new")).collect();

        // Assert
        assert!(results.iter().all(|result| result.is_err()));
        assert_eq!(std::fs::read_to_string(&victim).unwrap(), "victim");
        assert!(!target.exists());
    }

    #[test]
    fn git_metadata_reader_rejects_a_fifo_and_oversized_files() {
        // Arrange
        let (project, _home) = fixture("metadata");
        std::fs::write(project.join("small"), "gitdir: x\n").unwrap();
        std::fs::write(project.join("big"), "x".repeat(GIT_METADATA_MAX_BYTES as usize + 1)).unwrap();
        let fifo = project.join("fifo");
        let fifo_path = std::ffi::CString::new(fifo.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(fifo_path.as_ptr(), 0o600) }, 0);

        // Act: the FIFO has no writer, so a blocking open would hang here
        let small = read_git_metadata(&project.join("small"));
        let big = read_git_metadata(&project.join("big"));
        let from_fifo = read_git_metadata(&fifo);
        let from_directory = read_git_metadata(&project);

        // Assert
        assert_eq!(small.as_deref(), Some("gitdir: x\n"));
        assert_eq!(big, None);
        assert_eq!(from_fifo, None);
        assert_eq!(from_directory, None);
    }
}
