// Persistent sessions for chat tabs (Claude on ssh targets only).
// Starts the agent on the target, detached from the ssh session, and keeps its input and output in
// files on the target. The agent keeps running when the connection drops; on reconnect, the output
// so far is replayed and then the rest is relayed.
//
//   ~/.beckwell/sessions/<ID>/
//     in         FIFO. The agent opens it read-write (<>), so it does not hit EOF when no writer
//                is left
//     out.jsonl  All of the agent's stdout, appended
//     in.jsonl   A copy of the lines sent. Used to tell which of the replayed permission prompts
//                have been answered
//     pid / cwd / err / attach
//
// The JSON contents are not interpreted. Replay boundaries and the like are signalled with JSON
// lines the frontend can read (`beckwell_*`)
use crate::target::{Connection, Target};
use serde::Deserialize;
use std::time::Duration;

const COMMAND_TIMEOUT: Duration = Duration::from_secs(20);
// Stopping can take up to 60 seconds waiting for the lock, 5 seconds checking that the session is
// unused, and 5 seconds waiting for claude to exit
const STOP_TIMEOUT: Duration = Duration::from_secs(80);
// Length limit for the first message line shown in the list (so a long paste does not bloat the
// list output)
const TITLE_LINE_LENGTH: usize = 4000;

// The part shared by the target-side scripts.
// alive also checks the recorded start time, so that when a PID has been reused by another
// process (including another claude), it is not mistaken for a running session and stopped. The
// start time is the starttime in /proc/<pid>/stat (ticks since boot; unaffected by clock changes)
// where /proc exists, and otherwise (macOS) the lstart of ps with the locale and time zone fixed
// (ssh forwards the local LANG, so the format changes depending on which Mac connects).
// Where neither ps nor /proc exists, only kill -0 is used.
// detach stops the output of the previous relay (the tail that is a child of the sh recorded in
// attach) and removes attach. The tail is stopped only when its parent is that sh and its start
// time matches the record (so an unrelated process is not stopped if the PID was reused after the
// relay ended). Input forwarding is not stopped: stopping it while it writes a long line to the
// FIFO would leave a fragment that joins the next line. The forwarder checks attach before each
// line and exits before writing if it no longer belongs to its own relay. The relay sh exits on
// its own in the same way (which closes the previous connection's ssh).
// relaying checks whether the relay sh recorded in attach is alive as this session's relay.
// kid checks that the process is a child of this sh (even when stopping its own child, it does not
// stop it if the PID was reused after the child ended).
// lock is the per-session mutual exclusion (start, takeover, stop). lock is a symlink whose target
// is "PID:start time" of the sh holding it (the owner is set at the moment it is created, so there
// is no moment when the owner is unknown).
// It is taken over only when the holding sh has ended (including when the start time does not
// match). If it is alive but the lock cannot be taken for 15 seconds, and it is this session's
// relay, it is stopped and the lock taken over (it can be stuck writing the replay to a connection
// that dropped silently). An sh holding it to stop the session, or one that cannot be confirmed as
// a relay, is not stopped; we wait.
// Takeovers are serialized with steal, and inside it the lock is removed only when it is still the
// one whose owner was checked (so when several waiters see the same ended owner, a later one does
// not remove the lock that an earlier one already took over and re-acquired). Returns 2 if the
// lock cannot be taken within 60 seconds
const COMMON: &str = r#"umask 077
root="$HOME/.beckwell/sessions"
started() {
  if [ -r "/proc/$1/stat" ]; then
    sed 's/.*) //' "/proc/$1/stat" | cut -d ' ' -f 20
  else
    # Strip leading and trailing spaces (ps pads to align columns; reading it back from attach with
    # read drops them, so the comparison would not match)
    LC_ALL=C TZ=UTC ps -p "$1" -o lstart= 2>/dev/null | sed 's/^ *//; s/ *$//'
  fi
}
alive() {
  ap=$(cat "$1/pid" 2>/dev/null)
  [ -n "$ap" ] && kill -0 "$ap" 2>/dev/null || return 1
  [ -r "/proc/$ap/stat" ] || command -v ps >/dev/null 2>&1 || return 0
  [ "$(started "$ap")" = "$(cat "$1/started" 2>/dev/null)" ]
}
kid() {
  command -v ps >/dev/null 2>&1 || return 0
  [ "$(ps -p "$1" -o ppid= 2>/dev/null | tr -d ' ')" = "$$" ]
}
detach() {
  [ -f "$1/attach" ] || return 0
  read -r os _ ot ost < "$1/attach"
  [ -n "$ot" ] && [ "$(ps -p "$ot" -o ppid= 2>/dev/null | tr -d ' ')" = "$os" ] &&
    [ "$(started "$ot")" = "$ost" ] && kill "$ot" 2>/dev/null
  rm -f "$1/attach"
}
owner() { [ "$(cut -d ' ' -f 1 "$1/attach" 2>/dev/null)" = "$2" ]; }
relaying() {
  rs=$(cut -d ' ' -f 1 "$1/attach" 2>/dev/null)
  [ -n "$rs" ] && kill -0 "$rs" 2>/dev/null || return 1
  command -v ps >/dev/null 2>&1 || return 0
  ps -ww -p "$rs" -o args= 2>/dev/null | grep -Eq -- "beckwell-session (new|attach) $2( |\$)"
}
me_id="$$:$(started $$)"
owned() {
  kill -0 "${1%%:*}" 2>/dev/null || return 1
  [ -r "/proc/${1%%:*}/stat" ] || command -v ps >/dev/null 2>&1 || return 0
  [ "$(started "${1%%:*}")" = "${1#*:}" ]
}
lock() {
  li=0
  lw=0
  plo=
  until ln -s "$me_id" "$1/lock" 2>/dev/null; do
    [ -d "$1" ] || return 1
    lo=$(readlink "$1/lock" 2>/dev/null)
    if [ -n "$lo" ]; then
      [ "$lo" = "$plo" ] || { plo=$lo; lw=0; }
      lw=$((lw + 1))
      if ! owned "$lo"; then
        if mkdir "$1/steal" 2>/dev/null; then
          [ "$(readlink "$1/lock" 2>/dev/null)" = "$lo" ] && rm -f "$1/lock"
          rmdir "$1/steal"
        fi
      elif [ $lw -ge 75 ] && ps -ww -p "${lo%%:*}" -o args= 2>/dev/null | grep -Eq -- "beckwell-session (new|attach) $2( |\$)"; then
        kill "${lo%%:*}" 2>/dev/null
      fi
    fi
    li=$((li + 1))
    [ $li -ge 300 ] && return 2
    sleep 0.2
  done
}
unlock() { [ "$(readlink "$1/lock" 2>/dev/null)" = "$me_id" ] && rm -f "$1/lock"; }
# wlock is the mutual exclusion for writing one line. Like lock, it is a symlink whose target is
# "PID:start time" of the forwarder holding it.
# If the holding forwarder has ended (stopped in the middle of a write), it is released. Releases
# are serialized with wsteal (for the same reason as lock's steal).
# True when it is free (or was released), false when a live forwarder holds it
wfree() {
  wo=$(readlink "$1/wlock" 2>/dev/null) || return 0
  owned "$wo" && return 1
  if mkdir "$1/wsteal" 2>/dev/null; then
    [ "$(readlink "$1/wlock" 2>/dev/null)" = "$wo" ] && rm -f "$1/wlock"
    rmdir "$1/wsteal"
  fi
  return 0
}
"#;

// $1 = new | attach, $2 = the session ID, and for new the rest is the agent's argv.
// To detect a disconnect and clean up the remaining processes, the relay (input forwarding and
// tail) runs as child processes watched every second.
// The later connection wins (the previous connection's relay is stopped). When the connection
// drops silently, the previous connection lingers until the remote sshd notices, so with
// first-come-wins you could not reconnect. The lock is held from start, through cleaning up the
// previous relay and the replay, until we record ourselves in attach (so that two simultaneous
// connections do not both leave relays behind, and so that a start in progress does not look like
// an ended session)
const SESSION_SCRIPT: &str = r#"mode=$1
id=$2
d="$root/$id"
case "$mode" in
new)
  # Take the lock right after creating the directory. If a stop took the lock first and removed the
  # directory, exit without starting claude
  mkdir -p "$root" && mkdir "$d" && ln -s "$me_id" "$d/lock" && mkfifo "$d/in" ||
    { echo "beckwell: could not create $d" >&2; exit 1; }
  pwd -P > "$d/cwd"
  : >> "$d/out.jsonl"; : >> "$d/in.jsonl"
  shift 2
  # Where setsid is missing (macOS), use nohup only. SIGHUP does not reach a piped ssh session
  if command -v setsid >/dev/null 2>&1; then
    setsid nohup "$@" <>"$d/in" >>"$d/out.jsonl" 2>>"$d/err" &
  else
    nohup "$@" <>"$d/in" >>"$d/out.jsonl" 2>>"$d/err" &
  fi
  # The list decides what to show by whether pid exists, so write the start time before pid (so a
  # half-written state is never read).
  # If they cannot be written (e.g. out of space), stop the claude we started and exit (a claude
  # without a record would not appear in the list and could not be stopped)
  cp=$!
  if ! { started "$cp" > "$d/started.tmp" && mv "$d/started.tmp" "$d/started" &&
    echo "$cp" > "$d/pid.tmp" && mv "$d/pid.tmp" "$d/pid"; }; then
    kill "$cp" 2>/dev/null
    rm -rf "$d"
    echo "beckwell: could not record the agent in $d" >&2
    exit 1
  fi
  ;;
attach)
  if ! alive "$d"; then
    echo "beckwell: the persistent session $id is not running" >&2
    exit 3
  fi
  lock "$d" "$id"
  case $? in
  1) echo "beckwell: the persistent session $id is not running" >&2; exit 3 ;;
  2) echo "beckwell: the persistent session $id is busy. Try again" >&2; exit 5 ;;
  esac
  ;;
*) exit 2 ;;
esac
# If the agent we just started exits immediately, the watch below prints err and reports the end
p=$(cat "$d/pid" 2>/dev/null)
detach "$d"
# Wait until the previous forwarder has copied the line it is writing to in.jsonl (reading before
# the copy would miss a delivered line in beckwell_sent).
# The previous forwarder re-checks its ownership after taking wlock, so it never starts writing
# after attach has been removed.
# If a live forwarder does not release it within 10 seconds, exit without connecting (going live
# would leave the new forwarder waiting on wlock forever, and nothing would get through)
i=0
until wfree "$d"; do
  i=$((i + 1))
  if [ $i -ge 50 ]; then
    unlock "$d"
    echo "beckwell: the persistent session $id is busy. Try again" >&2
    exit 5
  fi
  sleep 0.2
done
awk '/^\{"type": *"(control_response|user)"/ { print "{\"type\":\"beckwell_sent\",\"payload\":" $0 "}" }' "$d/in.jsonl"
f="$d/out.jsonl"
n=$(wc -c < "$f")
n=$((n))
# Do not replay a half-written last line; leave it to tail
if [ "$n" -gt 0 ] && [ -n "$(head -c "$n" "$f" | tail -c 1 | tr -d '\n')" ]; then
  n=$((n - $(head -c "$n" "$f" | tail -n 1 | wc -c)))
fi
# Drop stream_event lines (partial message deltas) that come before a completed message
# (assistant).
# result lines do not start with type, but always come after assistant, so checking assistant
# alone is enough
head -c "$n" "$f" | awk '
  /^\{"type":"assistant"/ { for (i = 0; i < k; i++) if (b[i] !~ /^\{"type":"stream_event"/) print b[i]; k = 0; print; next }
  { b[k++] = $0 }
  END { for (i = 0; i < k; i++) print b[i] }'
echo '{"type":"beckwell_live"}'
# Record ourselves as the owner before forwarding starts (the app sends initialize right after
# connecting, so if the owner is not set when the forwarder reads the first line, it would think it
# was taken over and exit)
me=$$
echo "$me" > "$d/attach.$me" && mv "$d/attach.$me" "$d/attach"
# Pass on only complete lines up to the newline. Leaving a fragment of a line cut off mid-send in
# the FIFO would join it to the first line of the next connection and corrupt it.
# Write the copy after passing the line on (writing it first would replay a response cut off before
# delivery as already answered).
# Writing one line is serialized with wlock, and ownership is re-checked after taking it (so it
# does not mix with a half-written line from the previous connection's forwarder at the moment of
# takeover).
# attach is written under another name and then moved into place with mv (so the forwarder never
# reads an empty, half-rewritten file when checking ownership)
exec 6<&0
(
  exec 7> "$d/in" > /dev/null 2>&1
  # The PID of this forwarder (subshell). $$ is the parent sh's
  fp=$(exec sh -c 'echo "$PPID"')
  fid="$fp:$(started "$fp")"
  while IFS= read -r line <&6; do
    owner "$d" "$me" || break
    until ln -s "$fid" "$d/wlock" 2>/dev/null; do [ -d "$d" ] || exit 0; wfree "$d"; sleep 0.05; done
    if owner "$d" "$me"; then
      printf '%s\n' "$line" >&7
      printf '%s\n' "$line" >> "$d/in.jsonl"
    fi
    rm -f "$d/wlock"
  done
) &
e=$!
exec 6<&-
tail -c +"$((n + 1))" -f "$f" &
t=$!
echo "$me $e $t $(started "$t")" > "$d/attach.$me" && mv "$d/attach.$me" "$d/attach"
unlock "$d"
# claude's end is checked including the start time. The forwarder's end is checked including that
# it is our child (if the PID is used by another process after it ends, kill -0 would not notice)
while kill -0 "$e" 2>/dev/null && kid "$e" && owner "$d" "$me"; do
  if ! alive "$d"; then
    # Wait for tail to flush the last output
    sleep 2
    for c in "$t" "$e"; do kid "$c" && kill "$c" 2>/dev/null; done
    tail -n 20 "$d/err" >&2
    echo '{"type":"beckwell_session_ended"}'
    rm -rf "$d"
    exit 0
  fi
  sleep 1
done
# Do not remove attach. If it is replaced by a new connection's attach between checking the owner
# and removing it, we would remove that one.
# A leftover attach is cleaned up by detach on the next connection (which checks tail's parent then,
# so it does not stop anything even if the PID was reused)
kid "$t" && kill "$t" 2>/dev/null
# When the session is ended by End / ✕ in another tab, the stop script removes attach, so the loop
# above exits because we are no longer the owner.
# If claude has ended, this was not a takeover, so tell the connected tab it ended (otherwise it
# shows Reconnect)
alive "$d" || echo '{"type":"beckwell_session_ended"}'
exit 0
"#;

// Cleans up the directories of ended sessions, then prints the rest as
// "@@persistent <ID> <modified time (seconds)>", "@@cwd <directory>" and the first message line (if
// any), newest output first.
// When the PID is alive but the start time does not match, the session is only left out of the
// list, not removed. If the check were wrong, removing the directory of a running claude would
// leave a claude that is not in the list and cannot be stopped.
// A directory without pid yet is in the middle of starting, so it is left alone. One a relay is
// connected to (including one holding the lock while replaying) is also left alone, because that
// relay cleans it up
// (after noticing claude's end, the relay waits until the last output is flushed; removing it
// during that time would lose the last response)
const LIST_SCRIPT: &str = r#"cd "$root" 2>/dev/null || exit 0
for s in *; do
  [ -f "$s/pid" ] || continue
  alive "$s" && continue
  kill -0 "$ap" 2>/dev/null && continue
  relaying "$s" "$s" && continue
  # Connecting (attach does not exist yet during the replay) or stopping
  lo=$(readlink "$s/lock" 2>/dev/null) && owned "$lo" && continue
  detach "$s"
  rm -rf "$s"
done
# Newest first is decided by out.jsonl's modified time (the directory's modified time does not
# change when claude appends)
ls -t -- */out.jsonl 2>/dev/null | while IFS= read -r o; do
  s=${o%/out.jsonl}
  [ -f "$s/pid" ] || continue
  alive "$s" || continue
  echo "@@persistent $s $(date -r "$s/out.jsonl" +%s 2>/dev/null)"
  echo "@@cwd $(cat "$s/cwd" 2>/dev/null)"
  awk -v max=MAX 'length($0) <= max && /^\{"type":"user"/ && /"content":"/ { print; exit }' "$s/out.jsonl"
done
"#;

// SIGKILL if SIGTERM does not end it. Also stops a connection that is relaying, then removes the
// directory. Prints stopped if it stopped the session, kept if not.
// Runs inside the same lock as start and takeover (so a start in progress is not mistaken for an
// ended session, and no other tab can connect and send between the check and the stop).
// When $2 is unused, only stops a session nobody has used yet (automatic cleanup, e.g. when a tab
// is closed).
// It is not stopped if someone is connected (the relay sh recorded in attach is alive as this
// session's relay) or a user message has been sent.
// The relay of a tab that was just closed ends in about a second, so wait up to 5 seconds.
// When the PID is alive but the start time does not match, fail without stopping (do not stop a
// mistaken process, and do not remove the record)
const STOP_SCRIPT: &str = r#"d="$root/$1"
[ -d "$d" ] || { echo stopped; exit 0; }
lock "$d" "$1"
case $? in
1) echo stopped; exit 0 ;;
2) echo "beckwell: the persistent session $1 is busy. Try again" >&2; exit 5 ;;
esac
if [ "$2" = unused ]; then
  i=0
  while relaying "$d" "$1"; do
    i=$((i + 1))
    [ $i -ge 25 ] && { unlock "$d"; echo kept; exit 0; }
    sleep 0.2
  done
  if grep -Eq '^\{"type": *"user"' "$d/in.jsonl" 2>/dev/null; then
    unlock "$d"
    echo kept
    exit 0
  fi
fi
if ! alive "$d" && kill -0 "$ap" 2>/dev/null; then
  unlock "$d"
  echo "beckwell: could not confirm that process $ap is the agent of $1" >&2
  exit 4
fi
if alive "$d"; then
  kill "$ap"
  i=0
  while alive "$d" && [ $i -lt 10 ]; do sleep 0.5; i=$((i + 1)); done
  # If the PID was reused after it ended, alive is false, so nothing is sent
  alive "$d" && kill -9 "$ap"
fi
detach "$d"
rm -rf "$d"
echo stopped
"#;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersistentRequest {
    // ID created by the frontend (a UUID). Becomes the directory name on the target
    pub id: String,
    // true to connect to a running session. false to start a new one and connect
    pub attach: bool,
}

pub fn check_target(target: &Target) -> Result<(), String> {
    match target.connection {
        Connection::Ssh(_) => Ok(()),
        _ => Err("Persistent sessions are only available on ssh targets".to_string()),
    }
}

fn script(body: &str) -> String {
    format!("{}{}", COMMON, body)
}

// The argv run on the target. agent_argv is the agent's start command (unused for attach)
pub fn session_argv(request: &PersistentRequest, agent_argv: Vec<String>) -> Result<Vec<String>, String> {
    crate::claude_sessions::check_session_id(&request.id)?;
    let mut argv = vec![
        "sh".to_string(),
        "-c".to_string(),
        script(SESSION_SCRIPT),
        "beckwell-session".to_string(),
        if request.attach { "attach" } else { "new" }.to_string(),
        request.id.clone(),
    ];
    if !request.attach {
        argv.extend(agent_argv);
    }
    Ok(argv)
}

fn run_script(target: &Target, body: &str, args: &[&str], what: &str) -> Result<String, String> {
    run_script_within(target, body, args, what, COMMAND_TIMEOUT)
}

fn run_script_within(target: &Target, body: &str, args: &[&str], what: &str, timeout: Duration) -> Result<String, String> {
    let mut argv = vec!["sh".to_string(), "-c".to_string(), script(body), "beckwell-session".to_string()];
    argv.extend(args.iter().map(|a| a.to_string()));
    let command = crate::target::pipe_command(target, None, &argv);
    crate::claude_sessions::run_with(command, None, timeout, what).map(|out| String::from_utf8_lossy(&out).into_owned())
}

// The list of persistent sessions running on the target (returns LIST_SCRIPT's output as is; the
// frontend interprets it)
#[tauri::command]
pub async fn persistent_sessions(target: Option<String>) -> Result<String, String> {
    let (target, _config) = super::resolve_target(target.as_deref())?;
    check_target(&target)?;
    let body = LIST_SCRIPT.replace("MAX", &TITLE_LINE_LENGTH.to_string());
    // Do not block an async runtime thread while waiting for ssh to exit (same as claude_sessions)
    tauri::async_runtime::spawn_blocking(move || run_script(&target, &body, &[], "list the persistent sessions"))
        .await
        .map_err(|e| e.to_string())?
}

// Ends the agent of a persistent session and removes its record directory (Claude Code's own
// session record is kept).
// only_unused stops it only when nobody has used it yet (automatic cleanup, e.g. when a tab is
// closed).
// true if it was stopped. false when only_unused kept it because it had been used
#[tauri::command]
pub async fn persistent_session_stop(target: Option<String>, id: String, only_unused: Option<bool>) -> Result<bool, String> {
    let (target, _config) = super::resolve_target(target.as_deref())?;
    check_target(&target)?;
    crate::claude_sessions::check_session_id(&id)?;
    let mode = if only_unused.unwrap_or(false) { "unused" } else { "all" };
    // Waits up to 80 seconds, so do not block an async runtime thread
    let output = tauri::async_runtime::spawn_blocking(move || {
        run_script_within(&target, STOP_SCRIPT, &[&id, mode], "stop the persistent session", STOP_TIMEOUT)
    })
    .await
    .map_err(|e| e.to_string())??;
    Ok(output.trim() != "kept")
}

// The tests use sh scripts and Unix files (symlinks, FIFOs, permissions), so they run on Unix only
#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::process::{Child, ChildStdout, Command, Stdio};
    use std::sync::mpsc;
    use std::time::Instant;

    // Stop the processes still referencing the temporary directory (tail -f, the claude stand-in)
    // before removing it. tail -f keeps reading the files it opened even after the directory is
    // removed, so without stopping them they pile up with every test run
    fn cleanup(home: &std::path::Path) {
        let listing = Command::new("ps").args(["-eo", "pid=,args="]).output().unwrap().stdout;
        let home = home.to_string_lossy();
        for line in String::from_utf8_lossy(&listing).lines() {
            let line = line.trim_start();
            if let Some((pid, args)) = line.split_once(' ') {
                if args.contains(home.as_ref()) {
                    let _ = Command::new("kill").arg(pid).status();
                }
            }
        }
        let _ = std::fs::remove_dir_all(home.as_ref());
    }

    fn temp_home(name: &str) -> std::path::PathBuf {
        let home = std::env::temp_dir().join(format!("beckwell-persistent-{}-{}", name, std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        home
    }

    // Run the scripts with a local sh instead of on a target
    fn spawn(home: &std::path::Path, argv: &[String]) -> Child {
        Command::new(&argv[0])
            .args(&argv[1..])
            .current_dir(home)
            .env("HOME", home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    }

    fn run(home: &std::path::Path, body: &str, args: &[&str]) -> std::process::Output {
        let mut argv = vec!["sh".to_string(), "-c".to_string(), script(body), "beckwell-session".to_string()];
        argv.extend(args.iter().map(|a| a.to_string()));
        spawn(home, &argv).wait_with_output().unwrap()
    }

    // Read lines on another thread so waits have a time limit
    fn lines(stdout: ChildStdout) -> mpsc::Receiver<String> {
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if sender.send(line).is_err() {
                    break;
                }
            }
        });
        receiver
    }

    fn read_until(receiver: &mpsc::Receiver<String>, last: &str) -> Vec<String> {
        let mut received = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(10);
        while let Ok(line) = receiver.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            let done = line == last;
            received.push(line);
            if done {
                return received;
            }
        }
        panic!("did not receive {:?}; got {:?}", last, received);
    }

    // Write the PID and start time, the same as the script leaves at start (taken with the script's
    // started)
    fn record_pid(home: &std::path::Path, directory: &std::path::Path, pid: u32) {
        let started = run(home, "started \"$1\"", &[&pid.to_string()]).stdout;
        std::fs::write(directory.join("started"), started).unwrap();
        std::fs::write(directory.join("pid"), pid.to_string()).unwrap();
    }

    fn agent_pid(home: &std::path::Path, id: &str) -> String {
        std::fs::read_to_string(home.join(".beckwell/sessions").join(id).join("pid")).unwrap().trim().to_string()
    }

    fn is_alive(pid: &str) -> bool {
        Command::new("kill").args(["-0", pid]).status().unwrap().success()
    }

    // So that the ps check passes, start cat (standing in for the agent) through a symlink named
    // claude
    fn fake_claude(home: &std::path::Path) -> String {
        let path = home.join("claude");
        std::os::unix::fs::symlink("/bin/cat", &path).unwrap();
        path.to_string_lossy().into_owned()
    }

    fn request(id: &str, attach: bool) -> PersistentRequest {
        PersistentRequest { id: id.to_string(), attach }
    }

    #[test]
    fn session_keeps_running_after_disconnect_and_replays_on_attach() {
        // Arrange: start a new session with an agent that echoes back the lines it receives, and
        // send one line
        let home = temp_home("lifecycle");
        let id = "0f1e2d3c-aaaa-bbbb-cccc-000000000001";
        let argv = session_argv(&request(id, false), vec![fake_claude(&home)]).unwrap();
        let mut first = spawn(&home, &argv);
        let first_lines = lines(first.stdout.take().unwrap());
        read_until(&first_lines, r#"{"type":"beckwell_live"}"#);
        let mut stdin = first.stdin.take().unwrap();
        writeln!(stdin, r#"{{"type":"assistant","n":1}}"#).unwrap();
        writeln!(stdin, r#"{{"type":"control_response","response":{{"request_id":"r1"}}}}"#).unwrap();
        writeln!(stdin, r#"{{"type":"user","n":1}}"#).unwrap();
        stdin.flush().unwrap();
        read_until(&first_lines, r#"{"type":"user","n":1}"#);

        // Act: disconnect, then reconnect
        drop(stdin);
        let _ = first.wait();
        // The relay watches every second, so after a short wait it has stopped tail and exited
        let attach = std::fs::read_to_string(home.join(".beckwell/sessions").join(id).join("attach")).unwrap();
        // From the 4th field on is tail's start time, so look only at the 3 PID fields
        let relay: Vec<&str> = attach.split_whitespace().take(3).collect();
        let deadline = Instant::now() + Duration::from_secs(5);
        while relay.iter().any(|p| is_alive(p)) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(100));
        }
        let relay_cleaned_up = !relay.iter().any(|p| is_alive(p));
        let pid = agent_pid(&home, id);
        let mut second = spawn(&home, &session_argv(&request(id, true), vec![]).unwrap());
        let second_lines = lines(second.stdout.take().unwrap());
        let replayed = read_until(&second_lines, r#"{"type":"beckwell_live"}"#);
        let mut stdin = second.stdin.take().unwrap();
        writeln!(stdin, r#"{{"type":"user","n":2}}"#).unwrap();
        stdin.flush().unwrap();
        let live = read_until(&second_lines, r#"{"type":"user","n":2}"#);

        // Assert: the agent survives, and the sent responses and user messages, the output so far,
        // and the new output arrive in that order
        assert!(relay_cleaned_up);
        assert!(is_alive(&pid));
        assert_eq!(
            replayed,
            [
                r#"{"type":"beckwell_sent","payload":{"type":"control_response","response":{"request_id":"r1"}}}"#,
                r#"{"type":"beckwell_sent","payload":{"type":"user","n":1}}"#,
                r#"{"type":"assistant","n":1}"#,
                r#"{"type":"control_response","response":{"request_id":"r1"}}"#,
                r#"{"type":"user","n":1}"#,
                r#"{"type":"beckwell_live"}"#,
            ]
        );
        assert_eq!(live, [r#"{"type":"user","n":2}"#]);

        // Act: stop it
        drop(stdin);
        let stopped = run(&home, STOP_SCRIPT, &[id, "all"]);
        let _ = second.wait();

        // Assert
        assert!(stopped.status.success());
        assert!(!is_alive(&pid));
        assert!(!home.join(".beckwell/sessions").join(id).exists());
        cleanup(&home);
    }

    #[test]
    fn replay_drops_partial_messages_before_the_last_complete_message() {
        // Arrange: put the log in place directly, and run sleep in place of the agent
        let home = temp_home("replay");
        let id = "0f1e2d3c-aaaa-bbbb-cccc-000000000002";
        let directory = home.join(".beckwell/sessions").join(id);
        std::fs::create_dir_all(&directory).unwrap();
        let log = [
            r#"{"type":"user","message":{"content":"a"}}"#,
            r#"{"type":"stream_event","n":1}"#,
            r#"{"type":"control_request","request_id":"x"}"#,
            r#"{"type":"stream_event","n":2}"#,
            r#"{"type":"assistant","n":1}"#,
            r#"{"duration_ms":1,"type":"result"}"#,
            r#"{"type":"stream_event","n":3}"#,
        ];
        // The last line is half-written (no newline)
        std::fs::write(directory.join("out.jsonl"), format!("{}\n{{\"type\":\"stream_ev", log.join("\n"))).unwrap();
        std::fs::write(directory.join("in.jsonl"), "").unwrap();
        let sleeper = Command::new(fake_claude_sleep(&home)).arg("30").spawn().unwrap();
        record_pid(&home, &directory, sleeper.id());
        Command::new("mkfifo").arg(directory.join("in")).status().unwrap();
        // Open the FIFO read-write, like the real claude (without a reader, the relay's input
        // forwarder stays stuck opening the FIFO)
        let _fifo = std::fs::OpenOptions::new().read(true).write(true).open(directory.join("in")).unwrap();

        // Act
        let mut child = spawn(&home, &session_argv(&request(id, true), vec![]).unwrap());
        let receiver = lines(child.stdout.take().unwrap());
        let received = read_until(&receiver, r#"{"type":"beckwell_live"}"#);
        // Once the half-written line is completed, it arrives from tail
        let mut out = std::fs::OpenOptions::new().append(true).open(directory.join("out.jsonl")).unwrap();
        writeln!(out, "ent\",\"n\":4}}").unwrap();
        let completed = read_until(&receiver, r#"{"type":"stream_event","n":4}"#);

        // Assert: only the deltas before the completed message are dropped, and the order of the
        // other lines is unchanged
        assert_eq!(
            received,
            [
                r#"{"type":"user","message":{"content":"a"}}"#,
                r#"{"type":"control_request","request_id":"x"}"#,
                r#"{"type":"assistant","n":1}"#,
                r#"{"duration_ms":1,"type":"result"}"#,
                r#"{"type":"stream_event","n":3}"#,
                r#"{"type":"beckwell_live"}"#,
            ]
        );
        assert_eq!(completed, [r#"{"type":"stream_event","n":4}"#]);
        // Reap the relay before stopping (a zombie that has not been reaped passes kill -0, so the
        // lock it held could not be taken over. In a real connection, the sshd session that is the
        // relay's parent reaps it right away)
        drop(child.stdin.take());
        let _ = child.kill();
        let _ = child.wait();
        let _ = run(&home, STOP_SCRIPT, &[id, "all"]);
        cleanup(&home);
    }

    fn fake_claude_sleep(home: &std::path::Path) -> std::path::PathBuf {
        let path = home.join("claude-sleep");
        std::os::unix::fs::symlink("/bin/sleep", &path).unwrap();
        path
    }

    #[test]
    fn attach_fails_when_the_session_is_not_running() {
        // Arrange
        let home = temp_home("missing");

        // Act
        let output = spawn(&home, &session_argv(&request("0f1e2d3c-aaaa-bbbb-cccc-000000000003", true), vec![]).unwrap())
            .wait_with_output()
            .unwrap();

        // Assert: from exit code 3, the frontend decides there is nothing to reconnect to
        assert_eq!(output.status.code(), Some(3));
        assert!(String::from_utf8_lossy(&output.stderr).contains("is not running"));
        cleanup(&home);
    }

    #[test]
    fn session_end_is_reported_and_cleaned_up() {
        // Arrange: an agent that exits right away
        let home = temp_home("ended");
        let id = "0f1e2d3c-aaaa-bbbb-cccc-000000000004";
        let short = home.join("claude-short");
        std::os::unix::fs::symlink("/usr/bin/true", &short).unwrap();

        // Act
        let mut child = spawn(&home, &session_argv(&request(id, false), vec![short.to_string_lossy().into_owned()]).unwrap());
        let received = read_until(&lines(child.stdout.take().unwrap()), r#"{"type":"beckwell_session_ended"}"#);
        let _ = child.wait();

        // Assert
        assert_eq!(received.last().unwrap(), r#"{"type":"beckwell_session_ended"}"#);
        assert!(!home.join(".beckwell/sessions").join(id).exists());
        cleanup(&home);
    }

    #[test]
    fn list_shows_running_sessions_and_removes_ended_ones() {
        // Arrange: a running session, and a session whose agent has ended
        let home = temp_home("list");
        let root = home.join(".beckwell/sessions");
        let running = root.join("0f1e2d3c-aaaa-bbbb-cccc-000000000005");
        let ended = root.join("0f1e2d3c-aaaa-bbbb-cccc-000000000006");
        for directory in [&running, &ended] {
            std::fs::create_dir_all(directory).unwrap();
            std::fs::write(directory.join("cwd"), "/work/repo\n").unwrap();
        }
        std::fs::write(
            running.join("out.jsonl"),
            "{\"type\":\"system\"}\n{\"type\":\"user\",\"message\":{\"role\":\"user\",\"content\":\"hello\"}}\n",
        )
        .unwrap();
        let mut sleeper = Command::new(fake_claude_sleep(&home)).arg("30").spawn().unwrap();
        record_pid(&home, &running, sleeper.id());
        std::fs::write(ended.join("pid"), "999999").unwrap();
        // A session whose PID is alive although the start time differs from the record (PID reuse,
        // or a wrong check). It is left out of the list, and its directory is not removed so that a
        // claude is not lost if it was mistaken. That process is not stopped either
        let reused = root.join("0f1e2d3c-aaaa-bbbb-cccc-000000000007");
        std::fs::create_dir_all(&reused).unwrap();
        std::fs::write(reused.join("pid"), sleeper.id().to_string()).unwrap();
        std::fs::write(reused.join("started"), "Thu Jan  1 00:00:00 1970\n").unwrap();
        let body = LIST_SCRIPT.replace("MAX", "4000");

        // Act
        let output = run(&home, &body, &[]);

        // Assert
        assert_eq!(
            String::from_utf8_lossy(&output.stdout).lines().map(|l| l.split(' ').take(2).collect::<Vec<_>>().join(" ")).collect::<Vec<_>>(),
            [
                "@@persistent 0f1e2d3c-aaaa-bbbb-cccc-000000000005",
                "@@cwd /work/repo",
                "{\"type\":\"user\",\"message\":{\"role\":\"user\",\"content\":\"hello\"}}",
            ]
        );
        assert!(!ended.exists());
        assert!(reused.exists());
        assert!(is_alive(&sleeper.id().to_string()));
        let _ = sleeper.kill();
        let _ = sleeper.wait();
        cleanup(&home);
    }

    #[test]
    fn a_line_cut_off_by_a_disconnect_does_not_reach_the_agent() {
        // Arrange: an agent that echoes back the lines it receives
        let home = temp_home("partial");
        let id = "0f1e2d3c-aaaa-bbbb-cccc-000000000008";
        let mut first = spawn(&home, &session_argv(&request(id, false), vec![fake_claude(&home)]).unwrap());
        read_until(&lines(first.stdout.take().unwrap()), r#"{"type":"beckwell_live"}"#);

        // Act: send a line cut off before its newline, disconnect, reconnect and send one line
        let mut stdin = first.stdin.take().unwrap();
        write!(stdin, r#"{{"type":"user","cut":"#).unwrap();
        stdin.flush().unwrap();
        std::thread::sleep(Duration::from_millis(300));
        drop(stdin);
        let _ = first.wait();
        let mut second = spawn(&home, &session_argv(&request(id, true), vec![]).unwrap());
        let receiver = lines(second.stdout.take().unwrap());
        read_until(&receiver, r#"{"type":"beckwell_live"}"#);
        let mut stdin = second.stdin.take().unwrap();
        writeln!(stdin, r#"{{"type":"user","n":1}}"#).unwrap();
        stdin.flush().unwrap();
        let received = read_until(&receiver, r#"{"type":"user","n":1}"#);

        // Assert: the fragment does not join anything, and is left neither in the agent nor in the
        // copy
        assert_eq!(received, [r#"{"type":"user","n":1}"#]);
        // The copy is written after the line has been passed on, so the echo can come first
        let copy = home.join(".beckwell/sessions").join(id).join("in.jsonl");
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut sent = String::new();
        while sent.is_empty() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
            sent = std::fs::read_to_string(&copy).unwrap();
        }
        assert_eq!(sent, "{\"type\":\"user\",\"n\":1}\n");
        drop(stdin);
        let _ = run(&home, STOP_SCRIPT, &[id, "all"]);
        let _ = second.wait();
        cleanup(&home);
    }

    #[test]
    fn a_later_connection_takes_over_and_the_earlier_one_ends() {
        // Arrange
        let home = temp_home("takeover");
        let id = "0f1e2d3c-aaaa-bbbb-cccc-000000000009";
        let mut first = spawn(&home, &session_argv(&request(id, false), vec![fake_claude(&home)]).unwrap());
        read_until(&lines(first.stdout.take().unwrap()), r#"{"type":"beckwell_live"}"#);
        let _first_stdin = first.stdin.take().unwrap();

        // Act: another connection connects while the previous one is still connected
        let mut second = spawn(&home, &session_argv(&request(id, true), vec![]).unwrap());
        let receiver = lines(second.stdout.take().unwrap());
        read_until(&receiver, r#"{"type":"beckwell_live"}"#);
        let deadline = Instant::now() + Duration::from_secs(10);
        while first.try_wait().unwrap().is_none() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(100));
        }
        let mut stdin = second.stdin.take().unwrap();
        writeln!(stdin, r#"{{"type":"user","n":1}}"#).unwrap();
        stdin.flush().unwrap();

        // Assert: the previous connection ends, and the later one can send
        assert!(first.try_wait().unwrap().is_some());
        assert_eq!(read_until(&receiver, r#"{"type":"user","n":1}"#), [r#"{"type":"user","n":1}"#]);
        drop(stdin);
        let _ = run(&home, STOP_SCRIPT, &[id, "all"]);
        let _ = second.wait();
        cleanup(&home);
    }

    #[test]
    fn detach_does_not_kill_processes_that_are_not_children_of_the_recorded_relay() {
        // Arrange: after the relay ended, its PID was reused by another process (not the relay the
        // parent recorded)
        let home = temp_home("detach");
        let directory = home.join(".beckwell/sessions/x");
        std::fs::create_dir_all(&directory).unwrap();
        let mut unrelated = Command::new("sleep").arg("30").spawn().unwrap();
        std::fs::write(directory.join("attach"), format!("1 {} {}\n", unrelated.id(), unrelated.id())).unwrap();

        // Act
        let output = run(&home, "detach \"$root/x\"", &[]);

        // Assert: kill -0 also succeeds on an unreaped zombie, so whether it ended is checked with
        // try_wait
        std::thread::sleep(Duration::from_millis(200));
        assert!(output.status.success());
        assert!(unrelated.try_wait().unwrap().is_none());
        assert!(!directory.join("attach").exists());
        let _ = unrelated.kill();
        let _ = unrelated.wait();
        cleanup(&home);
    }

    #[test]
    fn stopping_only_an_unused_session_leaves_one_where_a_message_was_sent() {
        // Arrange: a session another tab connected to and sent a user message
        let home = temp_home("unused");
        let id = "0f1e2d3c-aaaa-bbbb-cccc-00000000000a";
        let mut child = spawn(&home, &session_argv(&request(id, false), vec![fake_claude(&home)]).unwrap());
        let receiver = lines(child.stdout.take().unwrap());
        read_until(&receiver, r#"{"type":"beckwell_live"}"#);
        let mut stdin = child.stdin.take().unwrap();
        // It must be recognized as a user message regardless of the JSON formatting (space after
        // the colon)
        writeln!(stdin, r#"{{"type": "user","message":{{"content":"hi"}}}}"#).unwrap();
        stdin.flush().unwrap();
        read_until(&receiver, r#"{"type": "user","message":{"content":"hi"}}"#);
        let pid = agent_pid(&home, id);
        // Leave nobody connected (while connected, it is kept whether or not there are messages)
        drop(stdin);
        let _ = child.wait();

        // Act
        let kept = run(&home, STOP_SCRIPT, &[id, "unused"]);
        let alive_after_unused_stop = is_alive(&pid);
        let stopped = run(&home, STOP_SCRIPT, &[id, "all"]);

        // Assert
        assert_eq!(String::from_utf8_lossy(&kept.stdout).trim(), "kept");
        assert!(alive_after_unused_stop);
        assert_eq!(String::from_utf8_lossy(&stopped.stdout).trim(), "stopped");
        assert!(!is_alive(&pid));
        assert!(!home.join(".beckwell/sessions").join(id).exists());
        cleanup(&home);
    }

    #[test]
    fn unused_stop_ends_a_session_without_messages() {
        // Arrange
        let home = temp_home("unused-empty");
        let id = "0f1e2d3c-aaaa-bbbb-cccc-00000000000b";
        let mut child = spawn(&home, &session_argv(&request(id, false), vec![fake_claude(&home)]).unwrap());
        read_until(&lines(child.stdout.take().unwrap()), r#"{"type":"beckwell_live"}"#);
        let pid = agent_pid(&home, id);
        // The tab was closed (the relay ends in about a second). Reap the relay (an unreaped zombie
        // passes kill -0 and looks still connected. In a real connection, the sshd session that is
        // the relay's parent reaps it right away)
        drop(child.stdin.take());
        let _ = child.wait();

        // Act
        let output = run(&home, STOP_SCRIPT, &[id, "unused"]);

        // Assert
        assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "stopped");
        assert!(!home.join(".beckwell/sessions").join(id).exists());
        assert!(!is_alive(&pid));
        cleanup(&home);
    }

    #[test]
    fn unused_stop_ignores_a_leftover_attach_whose_pid_was_reused() {
        // Arrange: the PID in an attach left by a dropped relay is used by an unrelated process
        let home = temp_home("unused-reused");
        let id = "0f1e2d3c-aaaa-bbbb-cccc-000000000014";
        let mut child = spawn(&home, &session_argv(&request(id, false), vec![fake_claude(&home)]).unwrap());
        read_until(&lines(child.stdout.take().unwrap()), r#"{"type":"beckwell_live"}"#);
        let pid = agent_pid(&home, id);
        drop(child.stdin.take());
        let _ = child.wait();
        let mut unrelated = Command::new(fake_claude_sleep(&home)).arg("30").spawn().unwrap();
        std::fs::write(home.join(".beckwell/sessions").join(id).join("attach"), format!("{} 1 2 x\n", unrelated.id())).unwrap();

        // Act
        let output = run(&home, STOP_SCRIPT, &[id, "unused"]);

        // Assert
        assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "stopped");
        assert!(!is_alive(&pid));
        let _ = unrelated.kill();
        let _ = unrelated.wait();
        cleanup(&home);
    }

    #[test]
    fn unused_stop_keeps_a_session_someone_is_connected_to() {
        // Arrange: another tab is connected (and has not sent anything yet)
        let home = temp_home("unused-connected");
        let id = "0f1e2d3c-aaaa-bbbb-cccc-00000000000d";
        let mut child = spawn(&home, &session_argv(&request(id, false), vec![fake_claude(&home)]).unwrap());
        read_until(&lines(child.stdout.take().unwrap()), r#"{"type":"beckwell_live"}"#);
        let pid = agent_pid(&home, id);

        // Act
        let output = run(&home, STOP_SCRIPT, &[id, "unused"]);

        // Assert
        assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "kept");
        assert!(is_alive(&pid));
        drop(child.stdin.take());
        let _ = run(&home, STOP_SCRIPT, &[id, "all"]);
        let _ = child.wait();
        cleanup(&home);
    }

    #[test]
    fn a_line_sent_right_after_connecting_reaches_the_agent() {
        // Arrange / Act: like the app, send right after connecting (without waiting for the replay
        // to end)
        let home = temp_home("early");
        let id = "0f1e2d3c-aaaa-bbbb-cccc-00000000000e";
        let mut child = spawn(&home, &session_argv(&request(id, false), vec![fake_claude(&home)]).unwrap());
        let mut stdin = child.stdin.take().unwrap();
        writeln!(stdin, r#"{{"type":"control_request","request_id":"initialize"}}"#).unwrap();
        stdin.flush().unwrap();
        let received = read_until(&lines(child.stdout.take().unwrap()), r#"{"type":"control_request","request_id":"initialize"}"#);

        // Assert: it arrives, and the connection is not dropped
        assert_eq!(received.last().unwrap(), r#"{"type":"control_request","request_id":"initialize"}"#);
        assert!(child.try_wait().unwrap().is_none());
        drop(stdin);
        let _ = run(&home, STOP_SCRIPT, &[id, "all"]);
        let _ = child.wait();
        cleanup(&home);
    }

    #[test]
    fn a_lock_left_by_a_dead_relay_is_taken_at_once() {
        // Arrange: a relay died while holding the lock
        let home = temp_home("lock");
        let id = "0f1e2d3c-aaaa-bbbb-cccc-00000000000c";
        let mut first = spawn(&home, &session_argv(&request(id, false), vec![fake_claude(&home)]).unwrap());
        read_until(&lines(first.stdout.take().unwrap()), r#"{"type":"beckwell_live"}"#);
        let lock = home.join(".beckwell/sessions").join(id).join("lock");
        // The relay releases the lock after printing beckwell_live
        let deadline = Instant::now() + Duration::from_secs(5);
        while lock.symlink_metadata().is_ok() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        std::os::unix::fs::symlink("999999:0", &lock).unwrap();

        // Act
        let started = Instant::now();
        let mut second = spawn(&home, &session_argv(&request(id, true), vec![]).unwrap());
        read_until(&lines(second.stdout.take().unwrap()), r#"{"type":"beckwell_live"}"#);

        // Assert: it connects without going through the 10-second wait
        assert!(started.elapsed() < Duration::from_secs(5));
        drop(first.stdin.take());
        drop(second.stdin.take());
        let _ = run(&home, STOP_SCRIPT, &[id, "all"]);
        let _ = first.wait();
        let _ = second.wait();
        cleanup(&home);
    }

    #[test]
    fn a_lock_whose_owner_pid_was_reused_is_taken_at_once() {
        // Arrange: the lock owner's PID is used by another process (with a different start time)
        let home = temp_home("lock-reused");
        let id = "0f1e2d3c-aaaa-bbbb-cccc-00000000000f";
        let mut first = spawn(&home, &session_argv(&request(id, false), vec![fake_claude(&home)]).unwrap());
        read_until(&lines(first.stdout.take().unwrap()), r#"{"type":"beckwell_live"}"#);
        let lock = home.join(".beckwell/sessions").join(id).join("lock");
        let deadline = Instant::now() + Duration::from_secs(5);
        while lock.symlink_metadata().is_ok() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        let mut unrelated = Command::new("sleep").arg("30").spawn().unwrap();
        std::os::unix::fs::symlink(format!("{}:not-its-start-time", unrelated.id()), &lock).unwrap();

        // Act
        let started = Instant::now();
        let mut second = spawn(&home, &session_argv(&request(id, true), vec![]).unwrap());
        read_until(&lines(second.stdout.take().unwrap()), r#"{"type":"beckwell_live"}"#);

        // Assert: it takes the lock without waiting, and does not stop that process
        assert!(started.elapsed() < Duration::from_secs(5));
        assert!(unrelated.try_wait().unwrap().is_none());
        drop(first.stdin.take());
        drop(second.stdin.take());
        let _ = first.wait();
        let _ = second.wait();
        let _ = run(&home, STOP_SCRIPT, &[id, "all"]);
        let _ = unrelated.kill();
        let _ = unrelated.wait();
        cleanup(&home);
    }

    #[test]
    fn detach_kills_the_recorded_tail_only_when_its_start_time_matches() {
        // Arrange: two pairs of a parent (standing in for the recorded relay sh) and a child
        // (standing in for tail)
        let home = temp_home("detach-start");
        let directory = home.join(".beckwell/sessions/x");
        std::fs::create_dir_all(&directory).unwrap();
        let pair = || {
            let mut parent = Command::new("sh").args(["-c", "sleep 30 & echo $!; wait"]).stdout(Stdio::piped()).spawn().unwrap();
            let mut line = String::new();
            BufReader::new(parent.stdout.take().unwrap()).read_line(&mut line).unwrap();
            (parent, line.trim().to_string())
        };
        let (mut reused_parent, reused_child) = pair();
        let (mut recorded_parent, recorded_child) = pair();
        let started_of = |pid: &str| String::from_utf8(run(&home, "started \"$1\"", &[pid]).stdout).unwrap().trim().to_string();

        // Act: a record with a wrong start time (parent and child PIDs reused), and a matching one
        std::fs::write(directory.join("attach"), format!("{} _ {} not-its-start-time\n", reused_parent.id(), reused_child)).unwrap();
        run(&home, "detach \"$root/x\"", &[]);
        std::fs::write(directory.join("attach"), format!("{} _ {} {}\n", recorded_parent.id(), recorded_child, started_of(&recorded_child))).unwrap();
        run(&home, "detach \"$root/x\"", &[]);
        std::thread::sleep(Duration::from_millis(300));

        // Assert: kill -0 also succeeds on an unreaped zombie, so check the state with ps
        let state = |pid: &str| String::from_utf8(Command::new("ps").args(["-p", pid, "-o", "stat="]).output().unwrap().stdout).unwrap().trim().to_string();
        assert!(!state(&reused_child).is_empty() && !state(&reused_child).starts_with('Z'));
        assert!(state(&recorded_child).is_empty() || state(&recorded_child).starts_with('Z'));
        for parent in [&mut reused_parent, &mut recorded_parent] {
            let _ = parent.kill();
            let _ = parent.wait();
        }
        let _ = Command::new("kill").arg(&reused_child).status();
        cleanup(&home);
    }

    #[test]
    fn list_orders_sessions_by_their_latest_output() {
        // Arrange: output was appended later to the session created first
        let home = temp_home("list-order");
        let root = home.join(".beckwell/sessions");
        let mut sleeper = Command::new(fake_claude_sleep(&home)).arg("30").spawn().unwrap();
        let older = root.join("0f1e2d3c-aaaa-bbbb-cccc-000000000010");
        let newer = root.join("0f1e2d3c-aaaa-bbbb-cccc-000000000011");
        for directory in [&older, &newer] {
            std::fs::create_dir_all(directory).unwrap();
            std::fs::write(directory.join("out.jsonl"), "{\"type\":\"system\"}\n").unwrap();
            record_pid(&home, directory, sleeper.id());
            std::thread::sleep(Duration::from_millis(1100));
        }
        let mut out = std::fs::OpenOptions::new().append(true).open(older.join("out.jsonl")).unwrap();
        writeln!(out, "{{\"type\":\"assistant\"}}").unwrap();
        drop(out);

        // Act
        let output = run(&home, &LIST_SCRIPT.replace("MAX", "4000"), &[]);

        // Assert
        let ids: Vec<String> = String::from_utf8_lossy(&output.stdout)
            .lines()
            .filter_map(|l| l.strip_prefix("@@persistent ").map(|r| r.split(' ').next().unwrap().to_string()))
            .collect();
        assert_eq!(ids, ["0f1e2d3c-aaaa-bbbb-cccc-000000000010", "0f1e2d3c-aaaa-bbbb-cccc-000000000011"]);
        let _ = sleeper.kill();
        let _ = sleeper.wait();
        cleanup(&home);
    }

    #[test]
    fn list_leaves_an_ended_session_to_its_connected_relay() {
        // Arrange: claude ended while connected, and the relay is waiting to flush the last output
        let home = temp_home("list-relay");
        let id = "0f1e2d3c-aaaa-bbbb-cccc-000000000013";
        let sleeper = fake_claude_sleep(&home).to_string_lossy().into_owned();
        let mut child = spawn(&home, &session_argv(&request(id, false), vec![sleeper, "1".to_string()]).unwrap());
        let receiver = lines(child.stdout.take().unwrap());
        read_until(&receiver, r#"{"type":"beckwell_live"}"#);
        std::thread::sleep(Duration::from_millis(2000));

        // Act: another tab fetches the list
        run(&home, &LIST_SCRIPT.replace("MAX", "4000"), &[]);

        // Assert: the directory stays until the relay cleans it up, and the relay reports the end
        assert!(home.join(".beckwell/sessions").join(id).exists());
        assert_eq!(read_until(&receiver, r#"{"type":"beckwell_session_ended"}"#).last().unwrap(), r#"{"type":"beckwell_session_ended"}"#);
        drop(child.stdin.take());
        let _ = child.wait();
        assert!(!home.join(".beckwell/sessions").join(id).exists());
        cleanup(&home);
    }

    #[test]
    fn attach_replays_a_line_the_previous_forwarder_is_still_writing() {
        // Arrange: the previous forwarder has passed a line to the FIFO but not yet copied it to
        // in.jsonl (it holds wlock)
        let home = temp_home("wlock");
        let id = "0f1e2d3c-aaaa-bbbb-cccc-000000000015";
        let mut first = spawn(&home, &session_argv(&request(id, false), vec![fake_claude(&home)]).unwrap());
        read_until(&lines(first.stdout.take().unwrap()), r#"{"type":"beckwell_live"}"#);
        drop(first.stdin.take());
        let _ = first.wait();
        let directory = home.join(".beckwell/sessions").join(id);
        let mut writer = Command::new(fake_claude_sleep(&home)).arg("30").spawn().unwrap();
        let started = String::from_utf8(run(&home, "started \"$1\"", &[&writer.id().to_string()]).stdout).unwrap();
        std::os::unix::fs::symlink(format!("{}:{}", writer.id(), started.trim()), directory.join("wlock")).unwrap();

        // Act: after connecting, the previous forwarder finishes the copy and releases wlock
        let mut second = spawn(&home, &session_argv(&request(id, true), vec![]).unwrap());
        let receiver = lines(second.stdout.take().unwrap());
        std::thread::sleep(Duration::from_millis(600));
        std::fs::write(directory.join("in.jsonl"), "{\"type\":\"user\",\"n\":1}\n").unwrap();
        std::fs::remove_file(directory.join("wlock")).unwrap();
        let replayed = read_until(&receiver, r#"{"type":"beckwell_live"}"#);

        // Assert
        assert_eq!(replayed.first().unwrap(), r#"{"type":"beckwell_sent","payload":{"type":"user","n":1}}"#);
        let _ = writer.kill();
        let _ = writer.wait();
        drop(second.stdin.take());
        let _ = run(&home, STOP_SCRIPT, &[id, "all"]);
        let _ = second.wait();
        cleanup(&home);
    }

    #[test]
    fn list_leaves_a_session_whose_lock_is_held_by_a_live_process() {
        // Arrange: claude has ended, but a relay in the middle of connecting (replaying, attach not
        // yet written) holds the lock
        let home = temp_home("list-lock");
        let directory = home.join(".beckwell/sessions/0f1e2d3c-aaaa-bbbb-cccc-000000000016");
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::write(directory.join("out.jsonl"), "{\"type\":\"result\"}\n").unwrap();
        let mut ended = Command::new("true").spawn().unwrap();
        let _ = ended.wait();
        record_pid(&home, &directory, ended.id());
        let mut holder = Command::new(fake_claude_sleep(&home)).arg("30").spawn().unwrap();
        let started = String::from_utf8(run(&home, "started \"$1\"", &[&holder.id().to_string()]).stdout).unwrap();
        std::os::unix::fs::symlink(format!("{}:{}", holder.id(), started.trim()), directory.join("lock")).unwrap();

        // Act
        run(&home, &LIST_SCRIPT.replace("MAX", "4000"), &[]);
        let kept = directory.join("out.jsonl").exists();
        let _ = holder.kill();
        let _ = holder.wait();
        run(&home, &LIST_SCRIPT.replace("MAX", "4000"), &[]);

        // Assert: kept while it is held, and cleaned up after it is released (the holding sh ended)
        assert!(kept);
        assert!(!directory.exists());
        cleanup(&home);
    }

    #[test]
    fn a_write_lock_left_by_a_killed_forwarder_does_not_block_input() {
        // Arrange: a wlock is left by a forwarder stopped in the middle of a write
        let home = temp_home("wlock-stale");
        let id = "0f1e2d3c-aaaa-bbbb-cccc-000000000017";
        let mut first = spawn(&home, &session_argv(&request(id, false), vec![fake_claude(&home)]).unwrap());
        read_until(&lines(first.stdout.take().unwrap()), r#"{"type":"beckwell_live"}"#);
        drop(first.stdin.take());
        let _ = first.wait();
        let mut killed = Command::new("true").spawn().unwrap();
        let _ = killed.wait();
        std::os::unix::fs::symlink(format!("{}:x", killed.id()), home.join(".beckwell/sessions").join(id).join("wlock")).unwrap();

        // Act: connect and send one line
        let mut second = spawn(&home, &session_argv(&request(id, true), vec![]).unwrap());
        let receiver = lines(second.stdout.take().unwrap());
        read_until(&receiver, r#"{"type":"beckwell_live"}"#);
        let mut stdin = second.stdin.take().unwrap();
        writeln!(stdin, r#"{{"type":"user","n":3}}"#).unwrap();
        stdin.flush().unwrap();

        // Assert: it reaches the agent (fake_claude echoes it back)
        assert_eq!(read_until(&receiver, r#"{"type":"user","n":3}"#).last().unwrap(), r#"{"type":"user","n":3}"#);
        drop(stdin);
        let _ = run(&home, STOP_SCRIPT, &[id, "all"]);
        let _ = second.wait();
        cleanup(&home);
    }

    #[test]
    fn attach_fails_while_a_live_forwarder_keeps_the_write_lock() {
        // Arrange: a live forwarder holds wlock and does not release it
        let home = temp_home("wlock-busy");
        let id = "0f1e2d3c-aaaa-bbbb-cccc-000000000018";
        let mut first = spawn(&home, &session_argv(&request(id, false), vec![fake_claude(&home)]).unwrap());
        read_until(&lines(first.stdout.take().unwrap()), r#"{"type":"beckwell_live"}"#);
        drop(first.stdin.take());
        let _ = first.wait();
        let mut writer = Command::new(fake_claude_sleep(&home)).arg("30").spawn().unwrap();
        let started = String::from_utf8(run(&home, "started \"$1\"", &[&writer.id().to_string()]).stdout).unwrap();
        std::os::unix::fs::symlink(format!("{}:{}", writer.id(), started.trim()), home.join(".beckwell/sessions").join(id).join("wlock")).unwrap();

        // Act
        let output = spawn(&home, &session_argv(&request(id, true), vec![]).unwrap()).wait_with_output().unwrap();

        // Assert: it does not go live, and ends as busy
        assert_eq!(output.status.code(), Some(5));
        assert!(!String::from_utf8_lossy(&output.stdout).contains("beckwell_live"));
        let _ = writer.kill();
        let _ = writer.wait();
        let _ = run(&home, STOP_SCRIPT, &[id, "all"]);
        cleanup(&home);
    }

    #[test]
    fn a_connected_tab_is_told_when_another_tab_ends_the_session() {
        // Arrange: a connected connection
        let home = temp_home("ended-elsewhere");
        let id = "0f1e2d3c-aaaa-bbbb-cccc-000000000012";
        let mut child = spawn(&home, &session_argv(&request(id, false), vec![fake_claude(&home)]).unwrap());
        let receiver = lines(child.stdout.take().unwrap());
        read_until(&receiver, r#"{"type":"beckwell_live"}"#);

        // Act: another tab ends the session
        let stopped = run(&home, STOP_SCRIPT, &[id, "all"]);

        // Assert: the connected connection is told it has ended
        assert_eq!(String::from_utf8_lossy(&stopped.stdout).trim(), "stopped");
        assert_eq!(read_until(&receiver, r#"{"type":"beckwell_session_ended"}"#).last().unwrap(), r#"{"type":"beckwell_session_ended"}"#);
        drop(child.stdin.take());
        let _ = child.wait();
        cleanup(&home);
    }

    #[test]
    fn session_argv_rejects_ids_that_could_escape_the_directory() {
        // Arrange / Act / Assert
        assert!(session_argv(&request("../x", true), vec![]).is_err());
        assert!(session_argv(&request("-rf", true), vec![]).is_err());
        let argv = session_argv(&request("abc", false), vec!["claude".into(), "-p".into()]).unwrap();
        assert_eq!(&argv[3..], ["beckwell-session", "new", "abc", "claude", "-p"]);
    }
}
