//! Projects on an SSH target. The records are changed by the same code as local ones (`projects.rs`);
//! this file is only how they are read from and written to the target's disk: short `sh` scripts over
//! ssh, which need nothing installed there.
//!
//! - Values are always arguments (`$1` …) or standard input, never put into the text of a script
//! - Symlinks are not followed and names are checked, as on the local side
//! - A write sends whole files, checks that all of them arrived, and renames them into place. They are
//!   collected in ~/.beckwell, not in the project, where an agent held to the projects folder by its
//!   sandbox could put a symlink in the way. The script goes into the project's folder and checks where
//!   it is before it writes, so the folder cannot be exchanged either. A write is
//!   refused when `beckwell.json` changed since it was read (another tab or another machine), and
//!   tried again from the start
//! - The settings are the target's own `~/.config/beckwell/config.yaml` (`projects.dir`, `indexDir`,
//!   `maxSubagents`). Its `config_override_command` is not run. Whether to ask before a sub-agent
//!   starts is decided by this machine's settings: agents on the target could write the target's

use std::collections::HashMap;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::*;
use crate::target::{Agent, Target};

const TIMEOUT: Duration = Duration::from_secs(20);
const TRANSFER_TIMEOUT: Duration = Duration::from_secs(90);
const PREVIEW_MAX_BYTES: u64 = 20 * 1024 * 1024;
const COMMIT_TRIES: usize = 4;
// What the commit script says when the record is not the one that was read
const CHANGED: &str = "beckwell: changed";

const COMMON: &str = r#"umask 077
unset CDPATH
fail() { printf '%s\n' "$1" >&2; exit 1; }
nl='
'
# Sets d to the folder of project $2 in root $1
project() {
  d="$1/$2"
  { [ -d "$d" ] && [ ! -L "$d" ] && [ -f "$d/beckwell.json" ] && [ ! -L "$d/beckwell.json" ]; } ||
    fail "Unknown project: $2. Use the project name returned by create_project or search_projects"
}
# Sets real to the real path of directory $1 (the x keeps a line break at the end of a name)
realdir() {
  real=$(cd -P -- "$1" 2>/dev/null && pwd -P && printf x) || fail "Failed to open $1 on the target"
  real=${real%x}; real=${real%"$nl"}
  case $real in *"$nl"*) fail "A folder name with a line break cannot be used" ;; esac
}
t= lock= mode=
clean() { [ -z "$t" ] || rm -rf "$t"; [ -z "$lock" ] || rmdir "$lock" 2>/dev/null; }
trap clean EXIT
trap 'exit 1' HUP INT TERM
# Goes into folder $2 of folder $1, which must be really there, and sets here to its real path
enter() {
  realdir "$1"
  { cd -P -- "$1/$2" 2>/dev/null && here=$(pwd -P) && [ "$here" = "${real%/}/$2" ]; } || fail "$1/$2 is not a directory"
}
# Keeps the other writers of the project entered out, until the script ends
take_lock() {
  i=0
  until mkdir .beckwell.lock 2>/dev/null; do
    # Left behind by a connection that was cut
    [ -z "$(find .beckwell.lock -prune -mmin +1 2>/dev/null)" ] || rmdir .beckwell.lock 2>/dev/null
    i=$((i + 1)); [ "$i" -le 50 ] || fail "$here is in use"
    sleep 0.2
  done
  lock="$here/.beckwell.lock"
}
# Collects standard input, and checks that all $1 bytes arrived
receive() {
  { mkdir -p "$HOME/.beckwell/staging" && t=$(mktemp -d "$HOME/.beckwell/staging/XXXXXXXXXX"); } 2>/dev/null || fail "Failed to write in ~/.beckwell on the target"
  off=0
  cat > "$t/in" || fail "Failed to write in ~/.beckwell on the target"
  [ "$(wc -c < "$t/in" | tr -d ' ')" = "$1" ] || fail "The connection was cut while sending. Nothing was saved"
}
# Takes the next $2 bytes of it as the file $1 below the folder entered. The new file has a name nobody can
# know before, is made only if nothing has that name, and is then renamed
put() {
  tail -c "+$((off + 1))" "$t/in" | head -c "$2" > "$t/out"
  [ "$(wc -c < "$t/out" | tr -d ' ')" = "$2" ] || fail "Failed to write $here/$1 on the target"
  s=; case $1 in */*) s=/${1%/*} ;; esac
  (
    at="$here$s"; cd -P -- ".$s" && [ "$(pwd -P)" = "${at:-/}" ] || fail "$here$s is not a directory"
    # A name can begin with a dash
    b=./${1##*/}; n=".beckwell-${t##*/}"
    { [ ! -L "$b" ] && [ ! -d "$b" ]; } || fail "$here/$1 is not a regular file"
    { (set -C; cat "$t/out" > "$n") 2>/dev/null && { [ -z "$mode" ] || chmod "$mode" "$n"; } && mv -f "$n" "$b"; } || { rm -f "$n"; fail "Failed to write $here/$1 on the target"; }
  ) || exit 1
  off=$((off + $2))
}
"#;

const ENV_SCRIPT: &str = r#"printf '%s\n' "$HOME"
/usr/sbin/scutil --get LocalHostName 2>/dev/null || hostname 2>/dev/null || uname -n
c="$HOME/.config/beckwell/config.yaml"
[ ! -f "$c" ] || cat "$c"
"#;

// root, text of AGENTS.md, text of CLAUDE.md
const PREPARE_SCRIPT: &str = r#"mkdir -p "$1" || fail "Failed to create $1 on the target"
new() { [ -e "$1" ] || [ -L "$1" ] || (set -C; printf '%s' "$2" > "$1") 2>/dev/null || [ -e "$1" ] || fail "Failed to create $1 on the target"; }
new "$1/AGENTS.md" "$2"
new "$1/CLAUDE.md" "$3"
"#;

// root, name, size of PROJECT.md, size of beckwell.json. Prints the name it got
const CREATE_SCRIPT: &str = r#"n=1; p=$2
until mkdir "$1/$p" 2>/dev/null; do
  [ -e "$1/$p" ] || [ -L "$1/$p" ] || fail "Failed to create $1/$p on the target"
  n=$((n + 1)); [ "$n" -le 100 ] || fail "Too many projects of this name"
  p="$2-$n"
done
d="$1/$p"
undo() { clean; [ -f "$d/beckwell.json" ] || { cd /; rm -f "$d/PROJECT.md"; rmdir "$d" 2>/dev/null; }; }
trap undo EXIT
enter "$1" "$p"
receive "$(($3 + $4))"
put PROJECT.md "$3"
put beckwell.json "$4"
printf '%s\n' "$p"
"#;

// mark, root, project, then names of files in it. Prints each after a line "<mark> file|missing <name>", and
// "<mark> end". The checksum of the record is taken before the record is read, so a change in between only
// makes the commit start again
const FETCH_SCRIPT: &str = r#"m=$1; project "$2" "$3"; shift 3
printf '\n%s sum %s\n' "$m" "$(cksum < "$d/beckwell.json")"
for f do
  case $f in */*) [ ! -L "$d/${f%/*}" ] || fail "$d/${f%/*} is a symbolic link" ;; esac
  if [ -L "$d/$f" ]; then fail "$d/$f is a symbolic link"
  elif [ -f "$d/$f" ]; then
    [ "$(wc -c < "$d/$f" | tr -d ' ')" -le MAX ] || fail "$d/$f is too large"
    printf '\n%s file %s\n' "$m" "$f"; cat "$d/$f" || fail "Failed to read $d/$f"
  elif [ -e "$d/$f" ]; then fail "$d/$f is not a regular file"
  else printf '\n%s missing %s\n' "$m" "$f"
  fi
done
printf '\n%s end\n' "$m"
"#;

// root, project, checksum of the record that was read, then names and sizes of the files, the record last
const COMMIT_SCRIPT: &str = r#"project "$1" "$2"; enter "$1" "$2"; sum=$3; shift 3
total=0; i=0
for a do i=$((i + 1)); [ $((i % 2)) = 1 ] || total=$((total + a)); done
receive "$total"
take_lock
{ [ ! -L beckwell.json ] && [ "$(cksum < beckwell.json)" = "$sum" ]; } || fail "beckwell: changed"
while [ $# -gt 0 ]; do
  case $1 in */*) mkdir "${1%/*}" 2>/dev/null ;; esac
  put "$1" "$2"; shift 2
done
echo saved
"#;

// mark, root. The records and summaries of the newest projects
const PROJECTS_SCRIPT: &str = r#"m=$1; cd "$2" 2>/dev/null || { printf '\n%s end\n' "$m"; exit 0; }
ls -1r | head -n LIMIT | while IFS= read -r p; do
  [ -d "$p" ] && [ ! -L "$p" ] && [ -f "$p/beckwell.json" ] && [ ! -L "$p/beckwell.json" ] || continue
  printf '\n%s record %s\n' "$m" "$p"; head -c MAX "$p/beckwell.json"
  [ -f "$p/PROJECT.md" ] && [ ! -L "$p/PROJECT.md" ] || continue
  printf '\n%s summary %s\n' "$m" "$p"; head -c MAX "$p/PROJECT.md"
done
printf '\n%s end\n' "$m"
"#;

// mark, root. The records of the projects changed last
const RECORDS_SCRIPT: &str = r#"m=$1; cd "$2" 2>/dev/null || { printf '\n%s end\n' "$m"; exit 0; }
n=0
ls -1t ./*/beckwell.json 2>/dev/null | while IFS= read -r p; do
  p=${p#./}; p=${p%/beckwell.json}
  [ -d "./$p" ] && [ ! -L "./$p" ] && [ -f "./$p/beckwell.json" ] && [ ! -L "./$p/beckwell.json" ] || continue
  printf '\n%s record %s\n' "$m" "$p"; head -c 262144 "./$p/beckwell.json"
  n=$((n + 1)); [ "$n" -lt LIMIT ] || break
done
printf '\n%s end\n' "$m"
"#;

// mark, index folder, own machine name. Without Full Disk Access, macOS lets a process started over ssh see that
// a folder in iCloud Drive is there, but not what is in it. Opening a file that iCloud has moved out of the Mac waits
// for the download, for ever when offline, so those get a few seconds; one still missing then is printed empty, which
// counts as unread
const INDEX_READ_SCRIPT: &str = r#"m=$1; i=$2; [ -d "$i" ] || i=${2%/*}
[ ! -d "$i" ] || ls "$i" >/dev/null 2>&1 || fail "$i cannot be read on the target. On a Mac, allow full disk access for remote users in the Remote Login settings"
cd "$2" 2>/dev/null || { printf '\n%s end\n' "$m"; exit 0; }
mac=; [ "$(uname)" != Darwin ] || mac=1
evicted() { [ -n "$mac" ] && case $(ls -lOd "$1" 2>/dev/null | awk '{ print $5 }') in *dataless*) true ;; *) false ;; esac; }
names() {
  for h in */; do
    h=${h%/}; [ "$h" != "$1" ] && [ -d "$h" ] && [ ! -L "$h" ] || continue
    ls -1r "./$h" | head -n LIMIT | while IFS= read -r f; do
      case $f in *.md) ;; *) continue ;; esac
      [ -f "./$h/$f" ] && [ ! -L "./$h/$f" ] && printf '%s\n' "$h/$f"
    done
  done
}
all=$(names "$3")
away=$(printf '%s\n' "$all" | while IFS= read -r f; do if [ -n "$f" ] && evicted "./$f"; then printf '%s\n' "$f"; fi; done)
if [ -n "$away" ]; then
  (printf '%s\n' "$away" | while IFS= read -r f; do head -c 1 "./$f"; done) >/dev/null 2>&1 </dev/null &
  n=0
  while [ "$n" -lt 8 ]; do
    sleep 1; n=$((n + 1))
    away=$(printf '%s\n' "$away" | while IFS= read -r f; do if evicted "./$f"; then printf '%s\n' "$f"; fi; done)
    [ -n "$away" ] || break
  done
fi
printf '%s\n' "$all" | while IFS= read -r f; do
  [ -n "$f" ] || continue
  printf '\n%s index %s\n' "$m" "$f"
  case "$nl$away$nl" in *"$nl$f$nl"*) ;; *) head -c MAX "./$f" ;; esac
done
printf '\n%s end\n' "$m"
"#;

// index folder, machine, file name, size. The folder above the index is not created (see Index::write)
const INDEX_WRITE_SCRIPT: &str = r#"for i in "$1" "$1/$2"; do [ -d "$i" ] || mkdir "$i" || fail "Failed to create $i on the target"; done
enter "$1" "$2"
receive "$4"
put "$3" "$4"
"#;

// root, project, cwd as given (may be empty). Prints cwd, the git working tree, and the project folder, all real
const WORKPLACE_SCRIPT: &str = r#"project "$1" "$2"; realdir "$d"; owner=$real
case $3 in
  '') ;;
  '~') realdir "$HOME" ;;
  '~/'*) realdir "$HOME/${3#??}" ;;
  /*) realdir "$3" ;;
  *) fail "cwd must be an absolute path or start with ~/" ;;
esac
w=$real; realdir "$HOME"; h=$real
while :; do
  [ ! "$w" -ef "${h:-/}" ] || fail "$w is too wide. Choose the repository or folder the task is about"
  [ -n "$h" ] && [ "$h" != / ] || break
  h=${h%/*}
done
[ ! "$w" -ef /System/Volumes/Data ] || fail "$w is too wide. Choose the repository or folder the task is about"
g=$w
until [ -e "$g/.git" ] || [ -L "$g/.git" ]; do
  [ -n "$g" ] || { g=$w; break; }
  g=${g%/*}
done
printf '%s\n%s\n%s\n' "$w" "${g:-/}" "$owner"
"#;

// The scripts for files begin with one of these two and WALK. They set p to the folder that $3 is relative to. hold
// goes into it to write there
// root, project
const IN_PROJECT: &str = r#"project "$1" "$2"; p=$d
hold() { enter "$1" "$2"; }
guard() { take_lock; }
"#;

// Nothing in $1 and $2: the scripts start in the folder. No lock: that would be a folder in the user's own files, and only
// Markdown edited in a preview is written here
const IN_FOLDER: &str = r#"realdir .; p=$real
hold() { here=${real%/}; cd -P -- "$real" || fail "Failed to open $real on the target"; }
guard() { :; }
"#;

// Sets p to the file $3, with no symlink on the way
const WALK: &str = r#"r=$3
while [ -n "$r" ]; do
  c=${r%%/*}; case $r in */*) r=${r#*/} ;; *) r= ;; esac
  p="${p%/}/$c"
  [ ! -L "$p" ] || fail "$p is a symbolic link"
  [ -e "$p" ] || fail "$p does not exist"
done
"#;

// Prints "<d|f> <size> <modified> <name>" for each entry
const LIST_SCRIPT: &str = r#"[ -d "$p" ] || fail "$p is not a directory"
n=0
for f in "$p"/* "$p"/.[!.]* "$p"/..?*; do
  { [ ! -L "$f" ] && [ -e "$f" ]; } || continue
  b=${f##*/}
  case $b in *"$nl"*|.DS_Store|.beckwell*) continue ;; esac
  if [ -d "$f" ]; then k=d s=0; elif [ -f "$f" ]; then k=f; s=$(wc -c < "$f" 2>/dev/null | tr -d ' '); else continue; fi
  printf '%s %s %s %s\n' "$k" "${s:-0}" "$(date -r "$f" +%s 2>/dev/null || echo 0)" "$b"
  n=$((n + 1)); [ "$n" -lt 1000 ] || break
done
"#;

// $4 is the size limit
const READ_SCRIPT: &str = r#"[ -f "$p" ] || fail "$p is not a regular file"
s=$(wc -c < "$p" | tr -d ' ')
[ "$s" -le "$4" ] || fail "This file is $((s / 1048576)) MB. Files over $(($4 / 1048576)) MB on a target are not previewed"
cat "$p"
"#;

// After WALK. $4 is the size of the text the edit started from and $5 the size of the new one; both are on standard input.
// The new file keeps who can read it (only the last three digits of the mode, which an agent may have set)
const WRITE_SCRIPT: &str = r#"[ -f "$p" ] || fail "$p is not a regular file"
hold "$1" "$2"
receive "$(($4 + $5))"
guard
# From here on by the folder entered, like put, not by the path checked before
s=; case $3 in */*) s=/${3%/*} ;; esac
b=./${3##*/}
at() { at="$here$s"; cd -P -- ".$s" 2>/dev/null && [ "$(pwd -P)" = "${at:-/}" ] && [ ! -L "$b" ] && [ -f "$b" ]; }
head -c "$4" "$t/in" | (at && cmp -s - "$b") || fail "beckwell: changed"
mode=$(at && { stat -c %a "$b" 2>/dev/null || stat -f %Lp "$b" 2>/dev/null; })
mode=${mode#"${mode%???}"}
off=$4
put "$3" "$5"
echo saved
"#;

#[derive(Debug, Clone)]
struct Env {
    root: String,
    index: Option<String>,
    max_subagents: u32,
    machine: String,
}

// The part of the target's config.yaml used here. Its other settings are for the Beckwell there
fn read_env(output: &str) -> Result<Env, String> {
    let mut parts = output.splitn(3, '\n');
    let (home, host) = (parts.next().unwrap_or_default(), parts.next().unwrap_or_default());
    if !home.starts_with('/') {
        return Err("Could not find the home directory on the target".into());
    }
    let invalid = |e: String| format!("~/.config/beckwell/config.yaml on the target cannot be used: {e}");
    let doc: serde_yaml::Value = serde_yaml::from_str(parts.next().unwrap_or_default()).map_err(|e| invalid(e.to_string()))?;
    let config: ProjectsConfig = match doc.get("projects") {
        Some(section) if !section.is_null() => serde_yaml::from_value(section.clone()).map_err(|e| invalid(e.to_string()))?,
        _ => ProjectsConfig::default(),
    };
    let expand = |path: &str| {
        let path = path.trim();
        let path = if path == "~" { home.to_string() } else { path.strip_prefix("~/").map_or(path.to_string(), |rest| format!("{home}/{rest}")) };
        if path.starts_with('/') { Ok(path.trim_end_matches('/').to_string()) } else { Err(invalid(format!("{path} is not an absolute path"))) }
    };
    Ok(Env {
        root: expand(config.dir.as_deref().unwrap_or(DEFAULT_ROOT))?,
        index: config.index_dir.as_deref().map(expand).transpose()?,
        max_subagents: config.max_subagents.unwrap_or(DEFAULT_MAX_SUBAGENTS),
        machine: folder_name(host),
    })
}

// The settings of each target, read when a project tab starts there
static ENVS: Mutex<Option<HashMap<String, Arc<Env>>>> = Mutex::new(None);

type Runner = Box<dyn Fn(&[String]) -> Command + Send + Sync>;

/// A target's projects folder.
pub struct Remote {
    run: Runner,
    env: Arc<Env>,
}

fn run(runner: &Runner, body: &str, args: &[&str], input: Option<Vec<u8>>, what: &str, timeout: Duration) -> Result<Vec<u8>, String> {
    let mut argv = vec!["sh".to_string(), "-c".to_string(), format!("{COMMON}{body}"), "beckwell-projects".to_string()];
    argv.extend(args.iter().map(|a| a.to_string()));
    crate::claude_sessions::run_with(runner(&argv), input, timeout, what)
}

/// Why project tabs cannot be used on a target, if they cannot.
pub fn check_target(target: &Target) -> Result<(), String> {
    match target.kind() {
        "kubernetes" => Err("Project tabs are not available on Kubernetes targets: the records would be lost with the pod".into()),
        _ => Ok(()),
    }
}

fn runner_for(target: &Target) -> Result<Runner, String> {
    check_target(target)?;
    let target = target.clone();
    Ok(Box::new(move |argv| crate::target::pipe_command(&target, None, argv)))
}

impl Remote {
    /// `refresh` reads the target's settings again.
    pub fn open(target: &Target, refresh: bool) -> Result<Self, String> {
        let run = runner_for(target)?;
        let known = ENVS.lock().unwrap_or_else(|p| p.into_inner()).as_ref().and_then(|envs| envs.get(&target.name).cloned());
        if let (Some(env), false) = (known, refresh) {
            return Ok(Self { run, env });
        }
        let remote = Self::connect(run)?;
        ENVS.lock().unwrap_or_else(|p| p.into_inner()).get_or_insert_with(HashMap::new).insert(target.name.clone(), remote.env.clone());
        Ok(remote)
    }

    fn connect(runner: Runner) -> Result<Self, String> {
        let output = run(&runner, ENV_SCRIPT, &[], None, "read the settings on the target", TIMEOUT)?;
        let env = read_env(&String::from_utf8_lossy(&output))?;
        Ok(Self { run: runner, env: Arc::new(env) })
    }

    fn call(&self, body: &str, args: &[&str], what: &str) -> Result<String, String> {
        run(&self.run, body, args, None, what, TIMEOUT).map(|out| String::from_utf8_lossy(&out).into_owned())
    }

    // Calls a script that prints files after marked lines. The mark cannot be in a file, since it is new each time
    fn read_marked(&self, body: &str, args: &[&str], what: &str) -> Result<Vec<(String, String, String)>, String> {
        let mark = format!("@@beckwell-{}", new_mark());
        let body = body.replace("MAX", &READ_MAX_BYTES.to_string()).replace("LIMIT", "300");
        let mut all = vec![mark.as_str()];
        all.extend(args);
        let output = String::from_utf8_lossy(&run(&self.run, &body, &all, None, what, TRANSFER_TIMEOUT)?).into_owned();
        let mut parts = Vec::new();
        for part in output.split(&format!("\n{mark} ")).skip(1) {
            let (head, text) = part.split_once('\n').ok_or("Unexpected output from the target")?;
            if head == "end" {
                return Ok(parts);
            }
            let (kind, name) = head.split_once(' ').ok_or("Unexpected output from the target")?;
            parts.push((kind.to_string(), name.to_string(), text.to_string()));
        }
        Err(format!("The connection was cut while trying to {what}"))
    }

    // The record, its checksum, and the other files (None: missing)
    fn fetch(&self, project: &str, files: &[&str]) -> Result<(ProjectRecord, String, Vec<Option<String>>), String> {
        if !is_project_name(project) {
            return Err(unknown_project(project));
        }
        let mut args = vec![self.env.root.as_str(), project, RECORD_FILE];
        args.extend(files);
        let mut sum = String::new();
        let mut found = Vec::new();
        for (kind, name, text) in self.read_marked(FETCH_SCRIPT, &args, "read the project")? {
            match kind.as_str() {
                "sum" => sum = name,
                "file" => found.push(Some(text)),
                _ => found.push(None),
            }
        }
        let record = found.first().cloned().flatten().ok_or_else(|| unknown_project(project))?;
        let record = serde_json::from_str(&record).map_err(|e| format!("Failed to parse {}/{RECORD_FILE} on the target: {e}", self.path(project)))?;
        Ok((record, sum, found.split_off(1)))
    }

    fn path(&self, project: &str) -> String {
        format!("{}/{project}", self.env.root)
    }

    // Reads the record, changes it, and writes it with the files. change returns the files (name, text), and
    // None when there is nothing to write
    fn change<T>(
        &self,
        project: &str,
        read: &[&str],
        mut change: impl FnMut(&mut ProjectRecord, Vec<Option<String>>) -> Result<(T, Option<Vec<(String, String)>>), String>,
    ) -> Result<(T, ProjectRecord), String> {
        for _ in 0..COMMIT_TRIES {
            let (mut record, sum, files) = self.fetch(project, read)?;
            let (result, files) = change(&mut record, files)?;
            let Some(mut files) = files else { return Ok((result, record)) };
            files.push((RECORD_FILE.into(), record_text(&record)?));
            let sizes: Vec<String> = files.iter().map(|(_, text)| text.len().to_string()).collect();
            let mut args = vec![self.env.root.as_str(), project, sum.as_str()];
            for ((name, _), size) in files.iter().zip(&sizes) {
                args.extend([name.as_str(), size.as_str()]);
            }
            let input = files.iter().flat_map(|(_, text)| text.bytes()).collect();
            match run(&self.run, COMMIT_SCRIPT, &args, Some(input), "save the project", TRANSFER_TIMEOUT) {
                Ok(output) if output.starts_with(b"saved") => return Ok((result, record)),
                Ok(_) => return Err("The target did not confirm that the project was saved".into()),
                Err(e) if e == CHANGED => continue,
                Err(e) => return Err(e),
            }
        }
        Err(format!("{project} is being changed by something else. Try again"))
    }

    pub fn prepare(&self) -> Result<String, String> {
        self.call(PREPARE_SCRIPT, &[&self.env.root, ROOT_AGENTS_MD, ROOT_CLAUDE_MD], "create the projects folder on the target")?;
        Ok(self.env.root.clone())
    }

    fn write_index(&self, project: &str, record: &ProjectRecord, summary: &str) -> Option<String> {
        let index = self.env.index.as_deref()?;
        let write = || {
            let text = index_text(&self.env.machine, project, &self.path(project), record, summary)?;
            let (name, size) = (format!("{project}.md"), text.len().to_string());
            run(&self.run, INDEX_WRITE_SCRIPT, &[index, &self.env.machine, &name, &size], Some(text.into_bytes()), "write the index", TIMEOUT)
        };
        write().err()
    }

    pub fn create(&self, topic: &str, title: &str, session: Option<SessionRef>, now: &str) -> Result<ProjectInfo, String> {
        let (title, base) = new_names(topic, title, now)?;
        self.prepare()?;
        let (record, summary) = new_record(&title, &self.env.machine, session, now);
        let json = record_text(&record)?;
        let sizes = [summary.len().to_string(), json.len().to_string()];
        let input = [summary.as_bytes(), json.as_bytes()].concat();
        let output = run(&self.run, CREATE_SCRIPT, &[&self.env.root, &base, &sizes[0], &sizes[1]], Some(input), "create the project", TIMEOUT)?;
        let project = String::from_utf8_lossy(&output).trim_end().to_string();
        if !is_project_name(&project) {
            return Err("The target did not confirm that the project was created. Search for it before creating it again".into());
        }
        let index_error = self.write_index(&project, &record, &summary);
        Ok(ProjectInfo { path: self.path(&project), project, title, index_error })
    }

    pub fn update_summary(&self, project: &str, update: SummaryUpdate, session: Option<SessionRef>, now: &str) -> Result<ProjectInfo, String> {
        let path = format!("{}/{SUMMARY_FILE}", self.path(project));
        let (text, record) = self.change(project, &[SUMMARY_FILE], |record, files| {
            let current = files.into_iter().next().flatten();
            let text = apply_summary(record, current.as_deref(), &path, update.clone(), session.clone(), now)?;
            Ok((text.clone(), Some(vec![(SUMMARY_FILE.into(), text)])))
        })?;
        let index_error = self.write_index(project, &record, &text);
        Ok(ProjectInfo { project: project.into(), path: self.path(project), title: record.title, index_error })
    }

    pub fn search(&self, query: &str) -> Result<SearchResult, String> {
        let words = query_words(query);
        let mut found = Vec::new();
        let mut last: Option<(String, ProjectRecord)> = None;
        let mut take = |last: Option<(String, ProjectRecord)>, summary: &str| {
            if let Some((project, record)) = last {
                found.extend(match_project(project.clone(), self.path(&project), record, summary, &words));
            }
        };
        for (kind, name, text) in self.read_marked(PROJECTS_SCRIPT, &[&self.env.root], "search the projects")? {
            if kind == "record" {
                take(last.take(), "");
                // One broken record must not hide the others
                last = serde_json::from_str(&text).ok().filter(|_| is_project_name(&name)).map(|record| (name, record));
            } else if last.as_ref().is_some_and(|(project, _)| *project == name) {
                take(last.take(), &text);
            }
        }
        take(last, "");
        let mut incomplete = None;
        if let Some(index) = &self.env.index {
            match self.read_marked(INDEX_READ_SCRIPT, &[index, &self.env.machine], "read the index") {
                Ok(files) => {
                    let total = files.len();
                    let results: Vec<_> = files.iter().map(|(_, name, text)| match_index_text(&format!("{index}/{name}"), text, &words)).collect();
                    let unread = results.iter().filter(|r| r.is_err()).count();
                    incomplete = (unread > 0).then(|| format!("{unread} of {total} records of other machines could not be read (iCloud may still be downloading them)"));
                    found.extend(results.into_iter().flatten().flatten());
                }
                Err(e) => incomplete = Some(format!("The records of other machines could not be read: {e}")),
            }
        }
        Ok(SearchResult { matches: best_matches(found), incomplete })
    }

    /// The working folder, its git working tree, the project's folder (all real paths) and the limit.
    pub fn workplace(&self, project: &str, cwd: Option<&str>) -> Result<(String, String, String, u32), String> {
        let cwd = cwd.map(str::trim).unwrap_or_default();
        if !is_project_name(project) {
            return Err(unknown_project(project));
        }
        if cwd.contains(char::is_control) {
            return Err("cwd cannot contain control characters".into());
        }
        let output = self.call(WORKPLACE_SCRIPT, &[&self.env.root, project, cwd], "check the folder")?;
        match output.lines().collect::<Vec<_>>()[..] {
            [cwd, tree, owner] => Ok((cwd.into(), tree.into(), owner.into(), self.env.max_subagents)),
            _ => Err("Unexpected output from the target".into()),
        }
    }

    pub fn add_subagent(&self, project: &str, new: NewSubagent, now: &str) -> Result<SubagentRecord, String> {
        self.change(project, &[], |record, _| Ok((apply_subagent(record, new.clone(), now)?, Some(Vec::new())))).map(|(subagent, _)| subagent)
    }

    pub fn save_report(&self, project: &str, id: u32, report: TurnReport, now: &str) -> Result<String, String> {
        let (turn, _) = self.change(project, &[], |record, _| {
            let (turn, text) = apply_report(record, id, report.clone(), now)?;
            Ok((turn, text.map(|text| vec![(report_name(id, turn), text)])))
        })?;
        Ok(format!("{}/{}", self.path(project), report_name(id, turn)))
    }

    pub fn subagents(&self, project: &str) -> Result<Vec<SubagentRecord>, String> {
        Ok(self.fetch(project, &[])?.0.subagents)
    }

    pub fn read_subagent(&self, project: &str, id: u32) -> Result<SubagentReport, String> {
        let record = self.subagents(project)?.into_iter().find(|s| s.id == id).ok_or_else(|| format!("Unknown sub-agent: {id}"))?;
        if record.turns == 0 {
            return Ok(SubagentReport { record, report: None, report_path: None });
        }
        let name = report_name(id, record.turns);
        let report = self.fetch(project, &[&name])?.2.into_iter().next().flatten().ok_or_else(|| format!("{name} is missing on the target"))?;
        Ok(SubagentReport { record, report: Some(report), report_path: Some(format!("{}/{name}", self.path(project))) })
    }

    pub fn files(&self) -> Files<'_> {
        Files::Projects(self)
    }

    pub fn list_projects(&self) -> Result<Vec<ProjectEntry>, String> {
        let records = self.read_marked(RECORDS_SCRIPT, &[&self.env.root], "list the projects")?;
        let parse = |(_, name, text): (String, String, String)| Some((name, serde_json::from_str(&text).ok()?));
        Ok(project_entries(records.into_iter().filter(|(_, name, _)| is_project_name(name)).filter_map(parse)))
    }
}

/// The files the explorer shows on a target.
pub enum Files<'a> {
    Projects(&'a Remote),
    // run starts in the folder
    Folder { run: Runner },
}

impl Files<'_> {
    // Works on any target, unlike projects: nothing is kept there
    pub fn of_folder(target: &Target, folder: Option<String>) -> Self {
        let target = target.clone();
        Files::Folder { run: Box::new(move |argv| crate::target::pipe_command(&target, folder.as_deref(), argv)) }
    }

    fn run(&self, body: &str, path: &str, more: &[&str], input: Option<Vec<u8>>, what: &str, timeout: Duration) -> Result<Vec<u8>, String> {
        let (runner, base, [root, project, rest]) = match self {
            Files::Projects(remote) => {
                let (project, rest) = split_path(path)?;
                (&remote.run, IN_PROJECT, [remote.env.root.as_str(), project, rest])
            }
            Files::Folder { run } => {
                if !path.is_empty() {
                    check_parts(path, path)?;
                }
                (run, IN_FOLDER, ["", "", path])
            }
        };
        let args = [&[root, project, rest], more].concat();
        run(runner, &format!("{base}{WALK}{body}"), &args, input, what, timeout)
    }

    pub fn list(&self, path: &str) -> Result<Vec<FileEntry>, String> {
        if let (Files::Projects(remote), "") = (self, path) {
            let names = remote.read_marked(RECORDS_SCRIPT, &[&remote.env.root], "list the projects")?;
            let mut names: Vec<String> = names.into_iter().map(|(_, name, _)| name).filter(|name| is_project_name(name)).collect();
            // The names start with the date: newest first
            names.sort_by(|a, b| b.cmp(a));
            return Ok(names.into_iter().map(|name| FileEntry { name, directory: true, size: 0, modified: None }).collect());
        }
        let output = self.run(LIST_SCRIPT, path, &[], None, "list the files", TIMEOUT)?;
        let mut entries: Vec<FileEntry> = String::from_utf8_lossy(&output)
            .lines()
            .filter_map(|line| {
                let mut parts = line.splitn(4, ' ');
                let (kind, size, modified, name) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
                Some(FileEntry { name: name.into(), directory: kind == "d", size: size.parse().ok()?, modified: modified.parse().ok().filter(|m| *m > 0) })
            })
            .collect();
        sort_files(&mut entries);
        Ok(entries)
    }

    pub fn read(&self, path: &str) -> Result<Vec<u8>, String> {
        self.run(READ_SCRIPT, path, &[&PREVIEW_MAX_BYTES.to_string()], None, "read the file", TRANSFER_TIMEOUT)
    }

    pub fn write(&self, path: &str, text: &str, original: &str) -> Result<(), String> {
        check_edit(path, text)?;
        let sizes = [original.len().to_string(), text.len().to_string()];
        let input = [original.as_bytes(), text.as_bytes()].concat();
        match self.run(WRITE_SCRIPT, path, &[&sizes[0], &sizes[1]], Some(input), "save the file", TRANSFER_TIMEOUT) {
            Ok(output) if output.starts_with(b"saved") => Ok(()),
            Ok(_) => Err("The target did not confirm that the file was saved".into()),
            Err(e) if e == CHANGED => Err(EDIT_CONFLICT.into()),
            Err(e) => Err(e),
        }
    }

    pub fn full_path(&self, path: &str) -> Result<String, String> {
        if let (Files::Projects(remote), "") = (self, path) {
            return Ok(remote.env.root.clone());
        }
        let output = self.run("printf '%s' \"$p\"", path, &[], None, "find the file", TIMEOUT)?;
        Ok(String::from_utf8_lossy(&output).into_owned())
    }
}

pub(super) fn new_mark() -> String {
    use std::hash::{BuildHasher, Hasher};
    // RandomState is seeded from the system's random numbers
    let random = || std::collections::hash_map::RandomState::new().build_hasher().finish();
    format!("{:016x}{:016x}", random(), random())
}

fn split_path(path: &str) -> Result<(&str, &str), String> {
    let (project, rest) = path.split_once('/').unwrap_or((path, ""));
    if !is_project_name(project) {
        return Err(unknown_project(project));
    }
    if path.contains('/') {
        check_parts(path, rest)?;
    }
    Ok((project, rest))
}

fn check_parts(path: &str, rest: &str) -> Result<(), String> {
    let bad = |part: &str| part.is_empty() || part == "." || part == ".." || part.contains(char::is_control);
    if rest.split('/').any(bad) { Err(format!("Invalid path: {path}")) } else { Ok(()) }
}

/// The agent can be used on the target, and the target can have project tabs.
pub fn check_agent(target: &Target, agent: Agent) -> Result<(), String> {
    check_target(target)?;
    target.check_agent(agent)
}

// They run the scripts with the local sh, with a folder of their own as the home of the "target"
#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};

    const NOW: &str = "2026-12-31T12:00:00+09:00";
    const LATER: &str = "2027-01-02T09:00:00+09:00";

    struct Server {
        home: PathBuf,
        remote: Remote,
    }

    impl Drop for Server {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.home);
        }
    }

    fn command(home: &Path, argv: &[String]) -> Command {
        let mut command = Command::new(&argv[0]);
        command.args(&argv[1..]).env_clear().env("HOME", home).env("PATH", std::env::var_os("PATH").unwrap()).current_dir("/");
        command
    }

    fn server(name: &str, config: &str) -> Server {
        // A name with characters the shell would act on
        let home = std::env::temp_dir().join(format!("beckwell remote $(x) '{name}'-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join(".config/beckwell")).unwrap();
        let home = home.canonicalize().unwrap();
        if !config.is_empty() {
            std::fs::write(home.join(".config/beckwell/config.yaml"), config).unwrap();
        }
        let at = home.clone();
        let remote = Remote::connect(Box::new(move |argv| command(&at, argv))).unwrap();
        Server { home, remote }
    }

    fn session(id: &str) -> Option<SessionRef> {
        Some(SessionRef { agent: "codex".into(), session_id: id.into() })
    }

    fn update(summary: &str) -> SummaryUpdate {
        SummaryUpdate { summary: summary.into(), status: None, replace_edited: false }
    }

    fn report(text: &str, key: &str) -> TurnReport {
        TurnReport { outcome: "finished".into(), text: text.into(), session_id: Some("t".into()), key: Some(key.into()) }
    }

    fn subagent() -> NewSubagent {
        NewSubagent { agent: Agent::Codex, title: "Fix".into(), cwd: "/r".into(), read_only: false }
    }

    // Leftovers of the scripts
    fn hidden(directory: &Path) -> Vec<String> {
        std::fs::read_dir(directory).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with('.')).collect()
    }

    #[test]
    fn the_records_of_a_target_are_the_same_as_local_ones() {
        let server = server("same", "");
        let info = server.remote.create("Login 'page'", "Fix; rm -rf \"$HOME\" `x`", session("s-1"), NOW).unwrap();
        let again = server.remote.create("Login 'page'", "Again", None, NOW).unwrap();
        assert_eq!((info.project.as_str(), again.project.as_str()), ("20261231-login-page", "20261231-login-page-2"));
        server.remote.update_summary(&info.project, update("日本語 $(touch x)\n\nwith 'quotes' and \\n"), session("s-2"), LATER).unwrap();

        // Read with the local code
        let root = server.home.join("beckwell-projects");
        let record = read_record(&root.join(&info.project)).unwrap();
        assert_eq!(record.title, "Fix; rm -rf \"$HOME\" `x`");
        assert_eq!(record.sessions.iter().map(|s| s.session_id.as_str()).collect::<Vec<_>>(), ["s-1", "s-2"]);
        assert!(std::fs::read_to_string(root.join(&info.project).join(SUMMARY_FILE)).unwrap().ends_with("日本語 $(touch x)\n\nwith 'quotes' and \\n\n"));
        assert_eq!(std::fs::read_to_string(root.join("CLAUDE.md")).unwrap(), ROOT_CLAUDE_MD);
        assert!(hidden(&root.join(&info.project)).is_empty());
        assert_eq!(std::fs::read_dir(server.home.join(".beckwell/staging")).unwrap().count(), 0);
        let found = server.remote.search("日本語 login").unwrap();
        assert_eq!(found.matches[0].project, info.project);
        assert_eq!(found.matches.len(), 2);
    }

    #[test]
    fn the_settings_are_the_ones_on_the_target() {
        let custom = server("settings", "startupCommand: x\nconfig_override_command: touch ran\nprojects:\n  dir: ~/work records\n  maxSubagents: 2\n  indexDir: ~/index\n  confirmSubagents: never\n");
        assert_eq!(custom.remote.env.root, custom.home.join("work records").to_string_lossy());
        assert_eq!(custom.remote.env.max_subagents, 2);
        assert!(!custom.home.join("ran").exists());
        let plain = server("defaults", "targets: []\n");
        assert_eq!(plain.remote.env.root, plain.home.join("beckwell-projects").to_string_lossy());
        assert!(plain.remote.env.index.is_none());

        assert!(read_env("/home/u\nhost\nprojects:\n  dir: here\n").unwrap_err().contains("config.yaml on the target"));
        assert!(read_env("/home/u\nhost\nprojects: [").is_err());
        assert_eq!(read_env("/home/u\nweb-1.example.com\n").unwrap().machine, "web-1");
        assert!(read_env("").is_err());
    }

    #[test]
    fn edits_and_files_of_the_user_are_kept() {
        let server = server("edits", "");
        let root = server.home.join("beckwell-projects");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("AGENTS.md"), "mine").unwrap();
        let info = server.remote.create("x", "X", None, NOW).unwrap();
        assert_eq!(std::fs::read_to_string(root.join("AGENTS.md")).unwrap(), "mine");
        std::fs::write(root.join(&info.project).join(SUMMARY_FILE), "notes").unwrap();
        assert!(server.remote.update_summary(&info.project, update("new"), None, NOW).unwrap_err().contains("replace_edited"));
        assert_eq!(std::fs::read_to_string(root.join(&info.project).join(SUMMARY_FILE)).unwrap(), "notes");
    }

    #[test]
    fn a_change_made_in_between_is_not_lost() {
        let server = server("between", "");
        let info = server.remote.create("x", "X", None, NOW).unwrap();
        let mut first = true;
        server
            .remote
            .change(&info.project, &[], |record, _| {
                if std::mem::take(&mut first) {
                    server.remote.add_subagent(&info.project, subagent(), NOW)?;
                }
                record.status = "done".into();
                Ok(((), Some(Vec::new())))
            })
            .unwrap();
        let record = server.remote.fetch(&info.project, &[]).unwrap().0;
        assert_eq!((record.status.as_str(), record.subagents.len()), ("done", 1));
    }

    #[test]
    fn a_cut_connection_saves_nothing_and_says_so() {
        let server = server("cut", "");
        let info = server.remote.create("x", "X", None, NOW).unwrap();
        let directory = server.home.join("beckwell-projects").join(&info.project);
        let before = std::fs::read(directory.join(RECORD_FILE)).unwrap();
        let (_, sum, _) = server.remote.fetch(&info.project, &[]).unwrap();
        let args = [server.remote.env.root.as_str(), &info.project, &sum, SUMMARY_FILE, "5", RECORD_FILE, "100"];
        let error = run(&server.remote.run, COMMIT_SCRIPT, &args, Some(b"only a part".to_vec()), "save", TIMEOUT).unwrap_err();
        assert!(error.contains("connection was cut"), "{error}");
        assert_eq!(std::fs::read(directory.join(RECORD_FILE)).unwrap(), before);
        assert!(hidden(&directory).is_empty());

        let args = [server.remote.env.root.as_str(), "20261231-new", "5", "100"];
        assert!(run(&server.remote.run, CREATE_SCRIPT, &args, Some(b"part".to_vec()), "create", TIMEOUT).is_err());
        assert!(!server.home.join("beckwell-projects/20261231-new").exists());

        // An ssh that cannot connect
        let gone = Remote { run: Box::new(|_| { let mut c = Command::new("sh"); c.args(["-c", "echo 'ssh: connect refused' >&2; exit 255"]); c }), env: server.remote.env.clone() };
        assert!(gone.update_summary(&info.project, update("a"), None, NOW).unwrap_err().contains("connect refused"));
        // One that ends early without an error
        let silent = Remote { run: Box::new(|_| Command::new("true")), env: server.remote.env.clone() };
        assert!(silent.search("").is_err());
        assert!(silent.create("a", "A", None, NOW).is_err());
    }

    #[test]
    fn reports_are_saved_once_and_read_back() {
        let server = server("reports", "");
        let info = server.remote.create("x", "X", None, NOW).unwrap();
        let id = server.remote.add_subagent(&info.project, subagent(), NOW).unwrap().id;
        assert!(server.remote.read_subagent(&info.project, id).unwrap().report.is_none());
        let path = server.remote.save_report(&info.project, id, report("answer", "k-1"), NOW).unwrap();
        assert_eq!(server.remote.save_report(&info.project, id, report("answer", "k-1"), LATER).unwrap(), path);
        assert!(std::fs::read_to_string(&path).unwrap().contains("answer"));
        let read = server.remote.read_subagent(&info.project, id).unwrap();
        assert_eq!((read.record.turns, read.report_path), (1, Some(path)));
        assert!(server.remote.save_report(&info.project, 9, report("a", "k"), NOW).is_err());
    }

    #[test]
    fn links_and_names_that_lead_elsewhere_are_refused() {
        let server = server("links", "");
        let info = server.remote.create("x", "X", None, NOW).unwrap();
        let root = server.home.join("beckwell-projects");
        let directory = root.join(&info.project);
        let secret = server.home.join("secret");
        std::fs::create_dir(&secret).unwrap();
        std::fs::write(secret.join("a"), "secret").unwrap();
        let link = |to: &Path, at: PathBuf| std::os::unix::fs::symlink(to, at).unwrap();

        link(&secret, directory.join(SUBAGENTS_DIR));
        let id = server.remote.add_subagent(&info.project, subagent(), NOW).unwrap().id;
        assert!(server.remote.save_report(&info.project, id, report("a", "k"), NOW).is_err());
        assert_eq!(std::fs::read_dir(&secret).unwrap().count(), 1);

        std::fs::remove_file(directory.join(SUMMARY_FILE)).unwrap();
        link(&secret.join("a"), directory.join(SUMMARY_FILE));
        assert!(server.remote.update_summary(&info.project, SummaryUpdate { replace_edited: true, ..update("b") }, None, NOW).is_err());
        assert_eq!(std::fs::read_to_string(secret.join("a")).unwrap(), "secret");
        assert!(!server.remote.search("secret").unwrap().matches.iter().any(|m| m.snippet.contains("secret")));

        link(&directory, root.join("20261231-link"));
        for project in ["20261231-link", "20261231-missing", "../x", "20261231-x/../..", "20261231-a\nb", ""] {
            assert!(server.remote.subagents(project).unwrap_err().contains("Unknown project"), "{project}");
        }
        let at = |path: &str| format!("{}/{path}", info.project);
        for path in [at("subagents/a"), at("PROJECT.md"), at("../x"), at(""), at("a//b"), "..".into()] {
            assert!(server.remote.files().read(&path).is_err(), "{path}");
        }
        assert!(!server.remote.files().list(&info.project).unwrap().iter().any(|e| e.name == "subagents" || e.name == SUMMARY_FILE));
    }

    // An agent that may write only in the projects folder, while a script is writing there
    #[test]
    fn a_folder_exchanged_during_a_write_does_not_lead_the_write_elsewhere() {
        let server = server("exchange", "");
        let project = server.remote.create("x", "X", None, NOW).unwrap().project;
        let id = server.remote.add_subagent(&project, subagent(), NOW).unwrap().id;
        let directory = server.home.join("beckwell-projects").join(&project);
        let outside = server.home.join("outside");
        std::fs::create_dir(&outside).unwrap();
        // The lock keeps the script waiting after it has gone into the folder
        std::fs::create_dir(directory.join(".beckwell.lock")).unwrap();
        std::thread::scope(|scope| {
            let write = scope.spawn(|| server.remote.save_report(&project, id, report("a", "k"), NOW));
            std::thread::sleep(Duration::from_millis(900));
            assert!(!std::fs::read_dir(&directory).unwrap().flatten().any(|e| e.file_name().to_string_lossy().starts_with(".beckwell-")));
            std::os::unix::fs::symlink(&outside, directory.join(SUBAGENTS_DIR)).unwrap();
            std::fs::rename(&directory, server.home.join("moved")).unwrap();
            std::os::unix::fs::symlink(&outside, &directory).unwrap();
            std::fs::remove_dir(server.home.join("moved/.beckwell.lock")).unwrap();
            assert!(write.join().unwrap().is_err());
        });
        assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0);
    }

    #[test]
    fn files_are_listed_and_read_up_to_the_limit() {
        let server = server("files", "");
        assert!(server.remote.files().list("").unwrap().is_empty());
        let info = server.remote.create("x", "X", None, NOW).unwrap();
        let directory = server.home.join("beckwell-projects").join(&info.project);
        std::fs::create_dir(directory.join("out")).unwrap();
        std::fs::write(directory.join("out/a b.bin"), [0u8, 255, 10, 13]).unwrap();
        std::fs::write(directory.join("-n"), "x").unwrap();
        let names = |path: &str| server.remote.files().list(path).unwrap().into_iter().map(|e| e.name).collect::<Vec<_>>();
        assert_eq!(names(""), std::slice::from_ref(&info.project));
        assert_eq!(names(&info.project), ["out", "-n", "beckwell.json", "PROJECT.md"]);
        let file = &server.remote.files().list(&format!("{}/out", info.project)).unwrap()[0];
        assert_eq!((file.size, file.directory, file.modified.is_some()), (4, false, true));
        assert_eq!(server.remote.files().read(&format!("{}/out/a b.bin", info.project)).unwrap(), [0, 255, 10, 13]);
        std::fs::File::create(directory.join("big")).unwrap().set_len(PREVIEW_MAX_BYTES + 1).unwrap();
        assert!(server.remote.files().read(&format!("{}/big", info.project)).unwrap_err().contains("not previewed"));
    }

    #[test]
    fn the_working_folder_is_resolved_on_the_target() {
        let server = server("workplace", "");
        let project = server.remote.create("x", "X", None, NOW).unwrap().project;
        let repository = server.home.join("repo");
        std::fs::create_dir_all(repository.join("src")).unwrap();
        std::fs::create_dir_all(repository.join(".git")).unwrap();
        std::os::unix::fs::symlink(repository.join("src"), server.home.join("link")).unwrap();
        let place = |cwd: &str| server.remote.workplace(&project, Some(cwd)).map(|(cwd, tree, _, _)| (PathBuf::from(cwd), PathBuf::from(tree)));

        assert_eq!(place("~/repo/src").unwrap(), (repository.join("src"), repository.clone()));
        assert_eq!(place("~/link").unwrap(), (repository.join("src"), repository.clone()));
        let own = server.remote.workplace(&project, None).unwrap();
        assert_eq!((own.0.as_str(), own.1.as_str()), (own.2.as_str(), own.2.as_str()));
        for wide in ["~", "~/", "/", server.home.parent().unwrap().to_str().unwrap()] {
            assert!(place(wide).unwrap_err().contains("too wide"), "{wide}");
        }
        for bad in ["repo", "~/missing", "$HOME/repo", "~/repo\n"] {
            assert!(place(&format!("{bad}{}", if bad.ends_with('\n') { "x" } else { "" })).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_index_of_a_target_is_shared_with_other_machines() {
        let server = server("index", "projects:\n  indexDir: ~/shared/index\n");
        let info = server.remote.create("x", "X", None, NOW).unwrap();
        // The folder above it is not made
        assert!(info.index_error.is_some());
        std::fs::create_dir(server.home.join("shared")).unwrap();
        let info = server.remote.update_summary(&info.project, update("wiki"), session("s"), LATER).unwrap();
        assert_eq!(info.index_error, None);
        let index = server.home.join("shared/index");
        let own = index.join(&server.remote.env.machine).join(format!("{}.md", info.project));
        assert!(std::fs::read_to_string(&own).unwrap().contains("wiki"));

        std::fs::create_dir(index.join("other")).unwrap();
        let theirs = std::fs::read_to_string(&own).unwrap().replace(&format!("machine: {}", server.remote.env.machine), "machine: other");
        std::fs::write(index.join("other/20261230-y.md"), theirs).unwrap();
        std::fs::write(index.join("other/20261230-z.md"), "broken").unwrap();
        let found = server.remote.search("wiki").unwrap();
        assert_eq!(found.matches.iter().map(|m| (m.machine == "other", m.on_this_machine)).collect::<Vec<_>>().len(), 2);
        assert!(found.matches.iter().any(|m| m.machine == "other" && !m.on_this_machine));
        assert!(found.incomplete.unwrap().starts_with("1 of 2"));
    }

    #[test]
    fn an_index_that_cannot_be_listed_is_not_taken_for_an_empty_one() {
        use std::os::unix::fs::PermissionsExt;
        let server = server("unreadable", "projects:\n  indexDir: ~/shared/index\n");
        server.remote.create("x", "X", None, NOW).unwrap();
        assert_eq!(server.remote.search("").unwrap().incomplete, None);
        let index = server.home.join("shared/index");
        std::fs::create_dir_all(&index).unwrap();
        for folder in [index.as_path(), index.parent().unwrap()] {
            let mode = |mode| std::fs::set_permissions(folder, std::fs::Permissions::from_mode(mode)).unwrap();
            mode(0o000);
            let listed = std::fs::read_dir(folder).is_ok();
            let found = server.remote.search("").unwrap();
            mode(0o700);
            // Root can list it all the same
            assert!(listed || found.incomplete.as_ref().unwrap().contains("cannot be read"), "{found:?}");
            assert_eq!(found.matches.len(), 1);
        }
    }

    // The way to a target except ssh: the scripts are started by a zsh login shell
    fn through_zsh(home: &Path) -> Remote {
        let at = home.to_path_buf();
        Remote::connect(Box::new(move |argv| {
            let mut command = crate::target::pipe_command(&Target::local(None), None, argv);
            command.env_clear().env("HOME", &at).env("SHELL", "/bin/zsh").env("PATH", "/usr/bin:/bin");
            command
        }))
        .unwrap()
    }

    #[test]
    fn a_target_without_settings_works_through_a_zsh_login_shell() {
        if !Path::new("/bin/zsh").exists() {
            return;
        }
        let base = server("zsh", "");
        std::fs::write(base.home.join(".zshrc"), "echo banner; echo noise >&2\nsetopt noclobber nullglob\ncd /\n").unwrap();
        assert!(!base.home.join(".config/beckwell/config.yaml").exists());
        let remote = through_zsh(&base.home);
        let root = base.home.join("beckwell-projects");
        assert_eq!((remote.env.root.as_str(), remote.env.index.is_none(), remote.env.max_subagents), (root.to_str().unwrap(), true, DEFAULT_MAX_SUBAGENTS));

        let info = remote.create("x", "it's $HOME", session("s-1"), NOW).unwrap();
        assert_eq!(info.index_error, None);
        remote.update_summary(&info.project, update("wiki"), session("s-2"), LATER).unwrap();
        let id = remote.add_subagent(&info.project, subagent(), NOW).unwrap().id;
        remote.save_report(&info.project, id, report("answer", "k"), NOW).unwrap();
        assert!(remote.read_subagent(&info.project, id).unwrap().report.unwrap().contains("answer"));
        assert_eq!(remote.workplace(&info.project, None).unwrap().0, root.join(&info.project).to_string_lossy());
        let found = remote.search("wiki").unwrap();
        assert_eq!((found.matches.len(), found.matches[0].title.as_str(), found.incomplete), (1, "it's $HOME", None));
    }

    // The whole way to a Mac target except ssh: a zsh login shell with a noisy rc and a short PATH, and an index with
    // a space in its path in which iCloud has moved files away
    #[cfg(target_os = "macos")]
    #[test]
    fn a_mac_target_works_through_its_login_shell() {
        let base = server("mac", "projects:\n  indexDir: ~/Mobile Documents/com~apple/index\n");
        let home = base.home.clone();
        let index = home.join("Mobile Documents/com~apple/index");
        std::fs::create_dir_all(index.join("other")).unwrap();
        // Says that a file is evicted: "away" always, "back" until it has been opened once
        std::fs::create_dir(home.join("bin")).unwrap();
        let ls = "#!/bin/sh\ncase \"$1 $2\" in '-lOd '*away.md) f=dataless ;; '-lOd '*back.md) n=$(cat \"$HOME/n\" 2>/dev/null)x; echo \"$n\" > \"$HOME/n\"; f=dataless; [ \"$n\" = x ] || f=- ;; *) exec /bin/ls \"$@\" ;; esac\necho \"-rw-r--r-- 1 u g $f 1 Jan 1 00:00 $2\"\n";
        std::fs::write(home.join("bin/ls"), ls).unwrap();
        std::fs::set_permissions(home.join("bin/ls"), std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        std::fs::write(home.join(".zshrc"), "echo banner; echo noise >&2\nexport PATH=\"$HOME/bin:/usr/bin:/bin\"\ncd /\n").unwrap();
        let remote = through_zsh(&home);
        assert_eq!(remote.env.machine, machine_name());

        let info = remote.create("x", "X", None, NOW).unwrap();
        assert_eq!(info.index_error, None);
        let info = remote.update_summary(&info.project, update("wiki"), session("s"), LATER).unwrap();
        assert_eq!(info.index_error, None);
        assert_eq!(remote.workplace(&info.project, None).unwrap().0, home.join("beckwell-projects").join(&info.project).to_string_lossy());

        let own = std::fs::read_to_string(index.join(&remote.env.machine).join(format!("{}.md", info.project))).unwrap();
        for name in ["here", "back", "away"] {
            std::fs::write(index.join(format!("other/{name}.md")), own.replace("title: X", &format!("title: {name}"))).unwrap();
        }
        let found = remote.search("wiki").unwrap();
        let mut titles: Vec<_> = found.matches.iter().map(|m| m.title.as_str()).collect();
        titles.sort();
        assert_eq!(titles, ["X", "back", "here"]);
        assert!(found.incomplete.unwrap().starts_with("1 of 3"));
    }

    #[test]
    fn the_files_of_any_folder_are_shown_and_edited() {
        let server = server("folder", "");
        let folder = server.home.join("it's $(x) work");
        std::fs::create_dir_all(folder.join("src/a b")).unwrap();
        std::fs::write(folder.join("README.md"), "one\n").unwrap();
        std::fs::write(folder.join("src/a b/-n.md"), "deep").unwrap();
        std::fs::write(server.home.join("outside.md"), "secret").unwrap();
        std::os::unix::fs::symlink(server.home.join("outside.md"), folder.join("link.md")).unwrap();
        let (at, work) = (server.home.clone(), folder.clone());
        let files = Files::Folder { run: Box::new(move |argv| { let mut c = command(&at, argv); c.current_dir(&work); c }) };
        let names = |path: &str| files.list(path).unwrap().into_iter().map(|e| e.name).collect::<Vec<_>>();

        assert_eq!(names(""), ["src", "README.md"]);
        assert_eq!(names("src/a b"), ["-n.md"]);
        assert_eq!(files.read("src/a b/-n.md").unwrap(), b"deep");
        assert_eq!(files.full_path("").unwrap(), folder.to_string_lossy());
        assert_eq!(files.full_path("src/a b").unwrap(), folder.join("src/a b").to_string_lossy());
        for path in ["../outside.md", "/", "src//a b", "link.md", "gone.md"] {
            assert!(files.read(path).is_err(), "{path}");
        }

        files.write("README.md", "two", "one\n").unwrap();
        files.write("src/a b/-n.md", "deeper", "deep").unwrap();
        assert_eq!(std::fs::read_to_string(folder.join("README.md")).unwrap(), "two");
        assert_eq!(std::fs::read_to_string(folder.join("src/a b/-n.md")).unwrap(), "deeper");
        assert_eq!(files.write("README.md", "three", "one\n").unwrap_err(), EDIT_CONFLICT);
        assert!(files.write("link.md", "x", "secret").is_err());
        // Nothing is left behind in the user's own folder
        let left: Vec<_> = std::fs::read_dir(&folder).unwrap().map(|e| e.unwrap().file_name()).filter(|name| name.to_string_lossy().starts_with(".beckwell")).collect();
        assert!(left.is_empty(), "{left:?}");

        // A container often starts in /
        let root = Files::Folder { run: Box::new({ let at = server.home.clone(); move |argv| command(&at, argv) }) };
        let below = folder.join("README.md").to_string_lossy()[1..].to_string();
        root.write(&below, "four", "two").unwrap();
        assert_eq!(root.full_path(&below).unwrap(), format!("/{below}"));
    }

    #[test]
    fn an_edit_is_saved_only_over_the_text_it_started_from() {
        use std::os::unix::fs::PermissionsExt;
        let server = server("edit", "");
        let project = server.remote.create("x", "X", session("s"), NOW).unwrap().project;
        let folder = server.home.join("beckwell-projects").join(&project);
        std::fs::create_dir(folder.join("a b")).unwrap();
        let (path, file) = (format!("{project}/a b/c$(x).md"), folder.join("a b/c$(x).md"));
        std::fs::write(&file, "one\n").unwrap();
        assert_eq!(server.remote.files().full_path(&path).unwrap(), file.to_string_lossy());
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o4644)).unwrap();
        server.remote.files().write(&path, "two\n\n", "one\n").unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "two\n\n");
        assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o7777, 0o644);
        assert_eq!(server.remote.files().write(&path, "three", "one\n").unwrap_err(), EDIT_CONFLICT);
        assert!(server.remote.files().write(&format!("{project}/new.md"), "x", "").is_err());
        assert!(server.remote.files().write(&format!("{project}/beckwell.json"), "{}", "").is_err());
        std::os::unix::fs::symlink(&file, folder.join("link.md")).unwrap();
        assert!(server.remote.files().write(&format!("{project}/link.md"), "x", "two\n\n").is_err());
        assert!(server.remote.files().full_path(&format!("{project}/link.md")).is_err());
        assert!(server.remote.files().full_path(&format!("{project}/gone.md")).is_err());
        assert_eq!(server.remote.files().full_path(&project).unwrap(), folder.to_string_lossy());
        std::fs::write(folder.join("-n.md"), "a").unwrap();
        server.remote.files().write(&format!("{project}/-n.md"), "b", "a").unwrap();
        assert_eq!(std::fs::read_to_string(folder.join("-n.md")).unwrap(), "b");
        assert!(hidden(&folder).is_empty() && hidden(&folder.join("a b")).is_empty());

        std::fs::create_dir_all(server.home.join("beckwell-projects/20200101-broken")).unwrap();
        std::fs::write(server.home.join("beckwell-projects/20200101-broken/beckwell.json"), "{").unwrap();
        let list = server.remote.list_projects().unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!((list[0].project.as_str(), list[0].sessions.len()), (project.as_str(), 1));
    }

    #[test]
    fn a_lock_left_by_a_cut_connection_is_taken_after_a_while() {
        let server = server("lock", "");
        let project = server.remote.create("x", "X", None, NOW).unwrap().project;
        let lock = server.home.join("beckwell-projects").join(&project).join(".beckwell.lock");
        std::fs::create_dir(&lock).unwrap();
        let old = std::time::SystemTime::now() - Duration::from_secs(300);
        std::fs::File::open(&lock).unwrap().set_modified(old).unwrap();
        server.remote.add_subagent(&project, subagent(), NOW).unwrap();
        assert!(!lock.exists());

        // An edit waits for the other writers too
        let file = lock.with_file_name("a.md");
        std::fs::write(&file, "one").unwrap();
        std::fs::create_dir(&lock).unwrap();
        let held = lock.clone();
        let release = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(600));
            std::fs::write(held.with_file_name("a.md"), "other").unwrap();
            std::fs::remove_dir(&held).unwrap();
        });
        assert_eq!(server.remote.files().write(&format!("{project}/a.md"), "two", "one").unwrap_err(), EDIT_CONFLICT);
        release.join().unwrap();
        assert!(!lock.exists());
    }
}
