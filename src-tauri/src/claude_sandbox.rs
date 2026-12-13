// Claude Code の sandbox の設定 (設定ファイルの sandbox.enabled) の読み書き。
// 手元のファイルを直接読むので、ローカルの接続先だけが対象
//
// 値の決まり方は Claude Code 自身に合わせる (実効値は `claude sandbox status` で確かめられる)。
// Claude Code は設定をキーごとに重ねるので、強い順に見て、sandbox.enabled を持つ最初のファイルの値になる:
//   1. リポジトリのルートの .claude/settings.local.json
//   2. 作業ディレクトリ (claude を起動したディレクトリ) の .claude/settings.local.json
//   3. 作業ディレクトリの .claude/settings.json
//   4. ~/.claude/settings.json
// ルートと作業ディレクトリの間のディレクトリと、ルートの .claude/settings.json は読まれない。
// `/sandbox` での切り替えは 1 に書かれる。managed settings と `--settings` は見ていない
use std::path::{Path, PathBuf};

const LOCAL_SETTINGS: &str = ".claude/settings.local.json";
const PROJECT_SETTINGS: &str = ".claude/settings.json";

const SETTINGS_MAX_BYTES: u64 = 16 * 1024 * 1024;
const GIT_METADATA_MAX_BYTES: u64 = 64 * 1024;

// 通常のファイルを max_bytes まで読む。それ以外 (FIFO、ディレクトリ、大きすぎるファイル) は None。
// 画面の表示のたびに、リポジトリの中のパスを読むのに使う。FIFO を普通に開くと書き手が来るまで止まるので、
// 待たずに開いてから、開いたハンドルのファイルの種類を確かめる。symlink は辿る (Claude Code も symlink の設定を読む)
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

// ファイルが無い・JSON として読めない・キーが無い時は None
fn read_enabled(path: &Path) -> Option<bool> {
    let content = read_regular_file(path, SETTINGS_MAX_BYTES)?;
    let json: serde_json::Value = serde_json::from_str(&content).ok()?;
    json.get("sandbox")?.get("enabled")?.as_bool()
}

// `.git` ファイルや worktree の管理ファイルを読む
fn read_git_metadata(path: &Path) -> Option<String> {
    read_regular_file(path, GIT_METADATA_MAX_BYTES)
}

// `.git` ファイルが指す先
enum GitFile {
    // linked worktree。値は本体のリポジトリのルート
    Worktree(PathBuf),
    // bare リポジトリの linked worktree。本体の側に作業ツリーが無い
    BareWorktree,
    // それ以外 (submodule、指す先が本物でないリンクなど)
    Other,
}

// `.git` ファイルが linked worktree のものかを調べる。
// submodule の `.git` ファイルは、指す先に commondir が無いので Other になる。
//
// Claude Code と同じく、リンクが本物の時だけ worktree として扱う。管理ディレクトリが
// <共通のディレクトリ>/worktrees/ の直下にあり、その gitdir が worktree の `.git` を指し返していること。
// 確かめないと、`.git` ファイルを置くだけで、別のリポジトリの設定を読み書きさせられる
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

// 作業ディレクトリから上へ辿り、最初に `.git` を持つディレクトリ。`.git` はファイル (submodule / worktree) でもよい。
// worktree は本体のリポジトリに読み替える。bare リポジトリの worktree は、本体の側にルートが無いので、
// 作業ディレクトリ自身にする (Claude Code も同じ。worktree のルートではない)。
// `.git` が symlink の時は読み替えない (Claude Code も同じ。辿ると、他のリポジトリの worktree の `.git` への
// リンクを置くだけで、そのリポジトリを指せる)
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

// symlink を解決した作業ディレクトリ。Claude Code は起動したディレクトリを実際のパスで扱うので、
// 上へ辿る時も実際の親をたどる (symlink の置いてある側の親ではない)
fn physical(directory: &Path) -> PathBuf {
    directory.canonicalize().unwrap_or_else(|_| directory.to_path_buf())
}

// Claude Code が個人用の設定 (.claude/settings.local.json) を置くディレクトリ。`/sandbox` もここに書く。
// git のリポジトリの中ならそのルート。git の管理外と、ホームディレクトリ自体がリポジトリのルートの時は、作業ディレクトリ。
// directory は physical を通したもの
fn local_settings_root(directory: &Path, home: &Path) -> PathBuf {
    match repository_root(directory) {
        Some(root) if !is_same_directory(&root, home) => root,
        _ => directory.to_path_buf(),
    }
}

// sandbox が有効か。どこにも値が無ければ無効 (Claude Code の既定)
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

// path を content で置き換える。書いている途中のファイルを Claude Code に読ませないよう、別名で書いてから置き換える。
// 別名のファイルは、必ず新しく作る。既にあるパスを開くと、そこに置かれた symlink を辿って別のファイルを上書きする。
//
// パーミッションは、元のファイルがあればそれを引き継ぐ (書いている間は自分だけが読める 0600 にしておく)。
// 無ければ、普通にファイルを作った時と同じ (umask に従う) にする
fn replace_file(path: &Path, content: &[u8]) -> std::io::Result<()> {
    use std::io::Write;

    let existing = match std::fs::metadata(path) {
        // rename はディレクトリへの書き込み権限だけで通るので、読み取り専用にしてあるファイルも置き換えられてしまう。
        // 直接書いた時と同じく断る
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

// 個人用の設定に sandbox.enabled を書く。他のキーは残す。
// 書く先は、値の決まり方の 1 (`/sandbox` と同じ)。作業ディレクトリの側 (2) に書いても、1 に値があれば負ける。
// リポジトリのルートを共有する他のセッション (別のサブディレクトリ、worktree) にも効く。
//
// `.claude` や設定ファイルが symlink の時は書かない。リンクの先がリポジトリの外にあると、
// このディレクトリの sandbox を切り替えたつもりで、別の場所の設定を書き換えることになる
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

// 接続先がローカルの時の、作業ディレクトリ。cwd の解釈は agent_start と同じ
fn local_project_directory(target: Option<String>, cwd: Option<String>) -> Result<Option<PathBuf>, String> {
    let (target, _config) = super::resolve_target(target.as_deref())?;
    // Claude Code の sandbox は macOS と Linux の機能で、Windows には無い。リモートと同じく対象外にする
    if !target.is_local() || cfg!(windows) {
        return Ok(None);
    }
    Ok(crate::agent_process::resolve_cwd(&target, cwd)?.map(PathBuf::from))
}

// sandbox が有効か。リモートの接続先 (設定ファイルを手元からは読めない) では None
#[tauri::command]
pub async fn claude_sandbox_status(target: Option<String>, cwd: Option<String>) -> Result<Option<bool>, String> {
    let Some(project_directory) = local_project_directory(target, cwd)? else {
        return Ok(None);
    };
    let home = dirs::home_dir().ok_or("Could not determine the home directory")?;
    Ok(Some(status(&project_directory, &home)))
}

// その作業ディレクトリの sandbox を有効 / 無効にする (同じリポジトリの他のセッションにも効く)。起動済みの claude には、起動し直すまで反映されないことがある
#[tauri::command]
pub async fn claude_sandbox_set(target: Option<String>, cwd: Option<String>, enabled: bool) -> Result<(), String> {
    let project_directory = local_project_directory(target, cwd)?
        .ok_or("The sandbox setting can only be changed on the local target")?;
    let home = dirs::home_dir().ok_or("Could not determine the home directory")?;
    set_enabled(&project_directory, &home, enabled).map(|_| ())
}

// sh のスクリプトと Unix のファイル (symlink・FIFO・権限) を使うテストなので、Unix でだけ走らせる
#[cfg(all(test, unix))]
mod tests {
    use super::*;

    // project は git の管理外のディレクトリ。git_init で、任意のディレクトリをリポジトリのルートにする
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

    // `git worktree add` が作るのと同じリンクを張る: worktree の `.git` ファイル、本体の側の管理ディレクトリ、
    // その commondir と、worktree を指し返す gitdir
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
        // Arrange: ルートと作業ディレクトリの間、ルートの共有の設定、リポジトリの上、のどれも読まれない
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
        // Arrange: git の管理外に置いた symlink が、リポジトリのサブディレクトリを指す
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

        // Act: 外側のリポジトリは見ない。submodule のルートの値は、作業ディレクトリの値より強い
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
        // Arrange: 共通のディレクトリが `.git` でない (bare)。本体の側にルートが無い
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
        // Arrange: 本体の local は false、利用者の設定は true。偽のリンクを辿ると false になる
        let (project, home) = fixture("forged");
        let main = project.join("main");
        let worktree = project.join("wt");
        git_init(&main);
        link_worktree(&main, &worktree);
        write_enabled(home.join(PROJECT_SETTINGS), true);
        write_enabled(main.join(LOCAL_SETTINGS), false);

        // 本物の worktree の `.git` ファイルを、無関係なディレクトリに複製する (指し返しが合わない)
        let copied = project.join("copied");
        std::fs::create_dir_all(&copied).unwrap();
        std::fs::copy(worktree.join(".git"), copied.join(".git")).unwrap();

        // 本物の worktree の `.git` ファイルへの symlink を置く
        let linked = project.join("linked");
        std::fs::create_dir_all(&linked).unwrap();
        std::os::unix::fs::symlink(worktree.join(".git"), linked.join(".git")).unwrap();

        // 本体の外に、commondir と指し返しの揃った管理ディレクトリを作る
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
        // Arrange: ルートも作業ディレクトリも有効。作業ディレクトリの側に書いても、ルートの値に負ける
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
        // 書いている間の 0600 とも、新しく作る時の既定とも違う値にする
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
        // Arrange: 設定ファイルの場所に FIFO。普通に開くと、書き手が来るまで止まる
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

        // 設定ファイルが symlink
        let file_link = project.join("file-link");
        std::fs::create_dir_all(file_link.join(".claude")).unwrap();
        std::os::unix::fs::symlink(outside.join("settings.local.json"), file_link.join(LOCAL_SETTINGS)).unwrap();

        // 指す先がまだ無い symlink
        let dangling = project.join("dangling");
        std::fs::create_dir_all(dangling.join(".claude")).unwrap();
        std::os::unix::fs::symlink(outside.join("missing.json"), dangling.join(LOCAL_SETTINGS)).unwrap();

        // `.claude` が symlink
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
        // Arrange: 次に使われる別名に、別のファイルへの symlink を先回りして置く
        let (project, _home) = fixture("planted");
        let victim = project.join("victim.json");
        std::fs::write(&victim, "victim").unwrap();
        let target = project.join("data.json");
        let sequence = TEMPORARY_FILE_SEQUENCE.load(std::sync::atomic::Ordering::Relaxed);
        for n in sequence..sequence + 64 {
            let planted = target.with_file_name(format!("data.json.tmp-{}-{}", std::process::id(), n));
            std::os::unix::fs::symlink(&victim, planted).unwrap();
        }

        // Act: 他のテストが並行して連番を進めても、先回りした範囲に収まる回数だけ試す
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

        // Act: FIFO は書き手がいないので、待つ開き方をするとここで止まる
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
