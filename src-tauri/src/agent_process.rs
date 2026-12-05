// チャットタブのバックエンド。エージェント (Claude Code の stream-json、Codex の app-server) を子プロセスとして起動し、
// stdin / stdout の JSON 行をフロントと中継する。JSON の中身は解釈しない
use serde::Serialize;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ExitStatus, Stdio};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use crate::target::{Agent, Target};
use tauri::{AppHandle, Emitter, Manager};

// 終了を促してから強制終了に切り替えるまでの猶予
const EXIT_TIMEOUT: Duration = Duration::from_secs(2);

struct AgentProcess {
    child: Child,
    stdin: Arc<Mutex<ChildStdin>>,
}

#[derive(Default)]
struct Processes {
    map: HashMap<u32, AgentProcess>,
    // これまでに受け付けた最大の ID。ページを再読み込みしても ID を再利用しないよう、フロントはこの次から採番する
    // (再利用すると、前のプロセスの残りイベントが新しいセッションに混ざる)
    highest_id: u32,
    // 全終了 (stop_all) のたびに進める。フロントは agent_reset で受け取った世代を agent_start に添える。
    // 再読み込み前のページが送った、処理待ちの agent_start を拒否するため
    generation: u64,
    // 終了待ちのスレッド。アプリの終了時に join して、SIGKILL へのフォールバックまで済ませる
    reaping: Vec<JoinHandle<()>>,
}

#[derive(Default)]
pub struct AgentState {
    processes: Mutex<Processes>,
}

#[derive(Clone, Serialize)]
struct AgentLine {
    id: u32,
    line: String,
}

#[derive(Clone, Serialize)]
struct AgentExit {
    id: u32,
    code: Option<i32>,
}

#[derive(Clone, Serialize)]
pub struct AgentStarted {
    // 起動したディレクトリ。リモートで指定が無い時は None (相手に接続した時のディレクトリで、手元からは分からない)
    cwd: Option<String>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentReset {
    highest_id: u32,
    generation: u64,
}

fn send_sigterm(child: &Child) {
    #[cfg(unix)]
    unsafe {
        libc::kill(child.id() as libc::pid_t, libc::SIGTERM);
    }
    #[cfg(not(unix))]
    let _ = child;
}

fn wait_exit(child: &mut Child, timeout: Duration) -> Option<ExitStatus> {
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Some(status),
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(50));
            }
            _ => return None,
        }
    }
}

// SIGTERM を送った後の子プロセスを回収する。猶予内に終わらなければ SIGKILL する。
// SIGKILL だと claude は実行中のツールのコマンドを止められず、そのコマンドが孤児として残る。
// SIGTERM なら claude が自分で止めてから終了するので、先にその機会を与える。
// アプリの終了がこの関数を待つので、どの待ちにも上限を付ける
fn reap(mut child: Child) {
    if wait_exit(&mut child, EXIT_TIMEOUT).is_some() {
        return;
    }
    let _ = child.kill();
    if wait_exit(&mut child, EXIT_TIMEOUT).is_some() {
        return;
    }
    // SIGKILL しても終わらないプロセスに、これ以上できることは無い。呼び出し元は待たせず、回収だけ続ける
    std::thread::spawn(move || {
        let _ = child.wait();
    });
}

// 一覧から取り除いたプロセスを終了させる。SIGTERM はこの場で送り、終了待ちは呼び出し元を待たせないよう別スレッドで行う
fn terminate(processes: &mut Processes, process: AgentProcess) {
    send_sigterm(&process.child);
    processes.reaping.retain(|handle| !handle.is_finished());
    processes.reaping.push(std::thread::spawn(move || reap(process.child)));
}

// 残っているプロセスを全て終了させ、世代を進める
fn stop_all(processes: &mut Processes) {
    processes.generation += 1;
    let drained: Vec<AgentProcess> = processes.map.drain().map(|(_, p)| p).collect();
    for process in drained {
        terminate(processes, process);
    }
}

// アプリの終了時に呼ぶ。終了待ちのスレッドが残ったままアプリが終了すると SIGKILL へのフォールバックが効かないので、終了を待つ
pub fn stop_all_and_wait(app_handle: &AppHandle) {
    let state = app_handle.state::<AgentState>();
    let handles = {
        let mut processes = state.processes.lock().unwrap();
        stop_all(&mut processes);
        std::mem::take(&mut processes.reaping)
    };
    for handle in handles {
        let _ = handle.join();
    }
}

// フロントの初期化時に呼ぶ。ページの再読み込みで、前のページが起動したプロセスが残っていれば終了させる。フロントは highest_id の次から採番し、以後の agent_start に世代を添える
#[tauri::command]
pub async fn agent_reset(app_handle: AppHandle) -> AgentReset {
    let state = app_handle.state::<AgentState>();
    let mut processes = state.processes.lock().unwrap();
    stop_all(&mut processes);
    AgentReset {
        highest_id: processes.highest_id,
        generation: processes.generation,
    }
}

// stdout / stderr を行ごとに読む。不正な UTF-8 が 1 行混ざっただけで中継を止めないよう、行ごとに置換する
fn for_each_line(reader: impl std::io::Read, mut on_line: impl FnMut(String)) {
    let mut reader = BufReader::new(reader);
    let mut buf = Vec::new();
    loop {
        buf.clear();
        match reader.read_until(b'\n', &mut buf) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        let line = String::from_utf8_lossy(&buf);
        let line = line.trim_end_matches(['\n', '\r']);
        if !line.trim().is_empty() {
            on_line(line.to_string());
        }
    }
}

// 起動するディレクトリ。cwd が空なら接続先の workingDirectory。それも無ければ、ローカルはホーム、
// リモートは None (相手に接続した時のディレクトリ)
pub fn resolve_cwd(target: &Target, cwd: Option<String>) -> Result<Option<String>, String> {
    let cwd = cwd
        .filter(|s| !s.trim().is_empty())
        .or_else(|| target.working_directory.clone());
    if !target.is_local() {
        // リモートのディレクトリは手元からは確かめられない。無ければ起動用のスクリプトの cd が失敗する
        return Ok(cwd);
    }
    let cwd = cwd
        .or_else(|| dirs::home_dir().map(|p| p.to_string_lossy().into_owned()))
        .ok_or("Could not determine the working directory")?;
    let cwd = crate::target::expand_home(&cwd);
    if !std::path::Path::new(&cwd).is_dir() {
        return Err(format!("Working directory does not exist: {}", cwd));
    }
    Ok(Some(cwd))
}

// エージェントを起動する。target は接続先の名前 (省略時はローカル)。
// resume は続きから始めるセッションの ID (Claude だけが使う。Codex はフロントが thread/resume を送る)。
// persistent があれば、接続先で切り離して動かすエージェントを起動するか、動いているものに繋ぐ (persistent_session.rs)
#[tauri::command]
pub async fn agent_start(
    id: u32,
    generation: u64,
    target: Option<String>,
    agent: Option<Agent>,
    cwd: Option<String>,
    model: Option<String>,
    resume: Option<String>,
    persistent: Option<crate::persistent_session::PersistentRequest>,
    app_handle: AppHandle,
) -> Result<AgentStarted, String> {
    let agent = agent.unwrap_or(Agent::Claude);
    let (target, _config) = super::resolve_target(target.as_deref())?;
    target.check_agent(agent)?;
    let mut cwd = resolve_cwd(&target, cwd)?;

    let mut argv = agent_argv(agent, target.is_local(), target.skip_permissions, model, resume)?;
    if let Some(persistent) = &persistent {
        if agent != Agent::Claude {
            return Err("Persistent sessions are only available for Claude".into());
        }
        crate::persistent_session::check_target(&target)?;
        // 繋ぎ直した時に、切断中に送った利用者のメッセージも出力から並べ直せるように
        argv.push("--replay-user-messages".into());
        argv = crate::persistent_session::session_argv(persistent, argv)?;
        // 繋ぐだけの時は、起動した時のディレクトリへ移らない (消されていても繋げるように)
        if persistent.attach {
            cwd = None;
        }
    }

    let state = app_handle.state::<AgentState>();
    // 世代の検査から登録までロックを握り続ける。起動してから登録するまでの間に stop_all
    // (ページの初期化・アプリの終了) が走ると、一覧に無いそのプロセスを止められない
    let (stdout, stderr) = {
        let mut processes = state.processes.lock().unwrap();
        if generation != processes.generation {
            return Err("The chat tabs were reset".into());
        }
        if processes.map.contains_key(&id) {
            return Err(format!("Agent process {} already exists", id));
        }
        processes.highest_id = processes.highest_id.max(id);

        // リモートの接続先では、子プロセスは ssh / kubectl になる。それを止めると相手のエージェントは
        // stdin の EOF を受け取り、実行中のツールを止めてから自分で終了する (永続セッションでは中継だけが終わる)
        let mut child = crate::target::agent_pipe_command(&target, cwd.as_deref(), &argv)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("Failed to start the agent: {}", e))?;

        let (Some(stdin), Some(stdout), Some(stderr)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            send_sigterm(&child);
            reap(child);
            return Err("Failed to open the pipes of the agent".into());
        };
        processes.map.insert(
            id,
            AgentProcess {
                child,
                stdin: Arc::new(Mutex::new(stdin)),
            },
        );
        (stdout, stderr)
    };

    let app_for_stderr = app_handle.clone();
    std::thread::spawn(move || {
        for_each_line(stderr, |line| {
            let _ = app_for_stderr.emit("agent_stderr", AgentLine { id, line });
        });
    });

    let app_for_stdout = app_handle.clone();
    std::thread::spawn(move || {
        for_each_line(stdout, |line| {
            let _ = app_for_stdout.emit("agent_event", AgentLine { id, line });
        });

        // stdout が閉じても (読み取りエラーでも) プロセスが生きていることがある。終了を確認できるまでは
        // 一覧に残して agent_stop / stop_all から止められるようにし、猶予を過ぎたらここから終了させる
        let state = app_for_stdout.state::<AgentState>();
        let deadline = Instant::now() + EXIT_TIMEOUT;
        let code = loop {
            let mut processes = state.processes.lock().unwrap();
            // 一覧に無ければ agent_stop / stop_all が取り除き済みで、終了処理はそちらが行う (agent_exit も送らない)
            let Some(process) = processes.map.get_mut(&id) else {
                return;
            };
            match process.child.try_wait() {
                Ok(Some(status)) => {
                    processes.map.remove(&id);
                    break status.code();
                }
                Ok(None) if Instant::now() < deadline => {}
                _ => {
                    if let Some(process) = processes.map.remove(&id) {
                        terminate(&mut processes, process);
                    }
                    break None;
                }
            }
            drop(processes);
            std::thread::sleep(Duration::from_millis(50));
        };
        let _ = app_for_stdout.emit("agent_exit", AgentExit { id, code });
    });

    Ok(AgentStarted { cwd })
}

// エージェントを JSON でやりとりするモードで起動するコマンド。
// local はローカルの接続先かどうか (Claude in Chrome は手元の Chrome 拡張と繋ぐので、ローカルだけ有効にする)
fn agent_argv(
    agent: Agent,
    local: bool,
    skip_permissions: bool,
    model: Option<String>,
    resume: Option<String>,
) -> Result<Vec<String>, String> {
    let model = model.filter(|m| !m.trim().is_empty());
    let argv: Vec<&str> = match agent {
        Agent::Claude => vec![
            "claude",
            "-p",
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
            "--verbose",
            "--include-partial-messages",
            "--permission-prompt-tool",
            "stdio",
        ],
        // モデルや承認の方針は渡さず、相手の ~/.codex/config.toml の既定に従う (skipPermissions の時だけ -c で上書きする)
        Agent::Codex => vec!["codex", "app-server"],
        // モデルと続きのセッションは、起動した後にフロントが ACP の要求で選ぶ
        Agent::OpenCode => vec!["opencode", "acp"],
        Agent::Pi => vec!["pi", "--mode", "rpc"],
        // aider には JSON で話すモードが無いので、aider が入った Python で中継 (エンジンの aider-bridge.py) を動かす
        Agent::Aider => vec!["sh", "-c", AIDER_LAUNCHER, "aider-bridge", AIDER_BRIDGE, "--no-fancy-input", "--no-pretty"],
        Agent::Shell => return Err("A shell cannot be opened in a chat tab".to_string()),
    };
    let mut argv: Vec<String> = argv.into_iter().map(String::from).collect();
    // -p (print) モードでは Claude in Chrome が既定で無効で、--chrome を渡した時だけ MCP の claude-in-chrome が載る (2.1.305 で確認)
    if agent == Agent::Claude && local {
        argv.push("--chrome".into());
    }
    if skip_permissions {
        argv.extend(agent.chat_skip_permissions_args().iter().map(|a| a.to_string()));
    }
    if let (Agent::Claude | Agent::Pi | Agent::Aider, Some(model)) = (agent, model) {
        check_argument(&model)?;
        argv.push("--model".into());
        argv.push(model);
    }
    match (agent, resume) {
        (Agent::Claude, Some(session_id)) => {
            crate::claude_sessions::check_session_id(&session_id)?;
            argv.push("--resume".into());
            argv.push(session_id);
        }
        (Agent::Pi, Some(session_id)) => {
            crate::claude_sessions::check_session_id(&session_id)?;
            argv.push("--session".into());
            argv.push(session_id);
        }
        _ => {}
    }
    Ok(argv)
}

const AIDER_BRIDGE: &str = include_str!("../../vendor/beckwell-ai-chat/src/aider-bridge.py");

// aider の実行ファイルの shebang から、aider が入った Python を探して中継を動かす ($1 が中継、残りが aider の引数)。
// uv / pipx / Homebrew の実行ファイルは `#!<python>` で、パスが長い (空白を含む) 時は pip と uv が
// `#!/bin/sh` の次の行に `'''exec' <python> "$0" "$@"` を書く (パスは '...' か "..." で囲むか、囲まない)。
// pyenv / asdf の shim や Nix のラッパーは shebang が bash なので、Python と取り違えないよう python* の時だけ使い、
// それ以外は aider を import できる python3 を探す (中継と同じく、作業ディレクトリを sys.path から外して試す)。見つからない時は BECKWELL_AIDER_PYTHON で指定できる
const AIDER_LAUNCHER: &str = r#"b=$1; shift
if [ -n "${BECKWELL_AIDER_PYTHON:-}" ]; then exec "$BECKWELL_AIDER_PYTHON" -c "$b" "$@"; fi
a=$(command -v aider) || { echo "aider is not installed (not found in PATH)" >&2; exit 127; }
IFS= read -r l < "$a" || l=
p=
case $l in
'#!/bin/sh'*)
  p=$(sed -n "2s/^'''exec' \(.*\) \"\$0\" \"\$@\"\$/\1/p" "$a")
  p=${p#[\"\']}; p=${p%[\"\']} ;;
'#!'*)
  s=${l#??}; s=${s# }; f=${s%% *}; r=${s#"$f"}; r=${r# }; r=${r%% *}
  case ${f##*/} in
  python*) p=$f ;;
  env) case $r in python*) p=$r ;; esac ;;
  esac ;;
esac
if [ -z "$p" ] && python3 -c 'import sys; del sys.path[0]; import aider' >/dev/null 2>&1; then p=python3; fi
[ -n "$p" ] && exec "$p" -c "$b" "$@"
echo "cannot find the Python that runs $a (set BECKWELL_AIDER_PYTHON)" >&2
exit 127"#;

// 起動の引数に置く値。`-` で始まるとオプションとして読まれるので断る。
// 断った値はエラーに含めない (誤って API キーなどを入れた時に、そのまま画面に出さないため)
fn check_argument(value: &str) -> Result<(), String> {
    if value.starts_with('-') || value.chars().any(char::is_control) {
        return Err("Invalid model name: it must not start with '-' or contain control characters".to_string());
    }
    Ok(())
}

// JSON 1 行を stdin に書く (JSON の組み立てはフロントが行う)
#[tauri::command]
pub async fn agent_write(id: u32, line: String, app_handle: AppHandle) -> Result<(), String> {
    let stdin = {
        let state = app_handle.state::<AgentState>();
        let processes = state.processes.lock().unwrap();
        processes
            .map
            .get(&id)
            .map(|p| Arc::clone(&p.stdin))
            .ok_or(format!("Agent process {} not found", id))?
    };

    let mut stdin = stdin.lock().unwrap();
    stdin
        .write_all(format!("{}\n", line).as_bytes())
        .and_then(|_| stdin.flush())
        .map_err(|e| format!("Failed to write to the agent: {}", e))
}

// ここで止めたプロセスには agent_exit を送らないので、止めた側 (フロント) が自分で状態を更新する
#[tauri::command]
pub async fn agent_stop(id: u32, app_handle: AppHandle) -> Result<(), String> {
    let state = app_handle.state::<AgentState>();
    let mut processes = state.processes.lock().unwrap();
    if let Some(process) = processes.map.remove(&id) {
        terminate(&mut processes, process);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agent_argv_adds_skip_permissions_arguments_of_each_agent() {
        // Arrange / Act
        let claude = agent_argv(Agent::Claude, false, true, Some("opus".into()), None).unwrap();
        let codex = agent_argv(Agent::Codex, false, true, None, None).unwrap();
        let plain_claude = agent_argv(Agent::Claude, false, false, None, None).unwrap();
        let plain_codex = agent_argv(Agent::Codex, false, false, None, None).unwrap();

        // Assert: Claude はフラグ、Codex は app-server の設定の上書き。--model はその後ろ
        assert!(claude.contains(&"--dangerously-skip-permissions".to_string()));
        assert_eq!(&claude[claude.len() - 2..], ["--model", "opus"]);
        assert_eq!(
            codex,
            ["codex", "app-server", "-c", "approval_policy=\"never\"", "-c", "sandbox_mode=\"danger-full-access\""]
        );
        assert!(!plain_claude.iter().any(|a| a.contains("dangerously")));
        assert_eq!(plain_codex, ["codex", "app-server"]);
        assert!(agent_argv(Agent::Shell, false, true, None, None).is_err());
    }

    #[test]
    fn agent_argv_starts_opencode_and_pi_in_their_json_modes() {
        // Arrange / Act
        let opencode = agent_argv(Agent::OpenCode, true, true, Some("openai/gpt-5".into()), Some("ses_1".into())).unwrap();
        let pi = agent_argv(Agent::Pi, false, true, Some("openai/gpt-5".into()), Some("01a23b69-9983".into())).unwrap();
        let plain_pi = agent_argv(Agent::Pi, false, false, None, None).unwrap();

        // Assert: OpenCode はモデルと続きを ACP の要求で選ぶので、引数に足さない
        assert_eq!(opencode, ["opencode", "acp"]);
        assert_eq!(pi, ["pi", "--mode", "rpc", "--model", "openai/gpt-5", "--session", "01a23b69-9983"]);
        assert_eq!(plain_pi, ["pi", "--mode", "rpc"]);
    }

    #[test]
    fn agent_argv_starts_aider_through_the_bridge() {
        // Arrange / Act
        let aider = agent_argv(Agent::Aider, true, true, Some("ollama_chat/qwen".into()), Some("ignored".into())).unwrap();
        let plain = agent_argv(Agent::Aider, false, false, None, None).unwrap();

        // Assert: 中継のスクリプトを $1 に渡し、aider の引数をその後ろに並べる。続きのセッションは aider に無い
        assert_eq!(&aider[..3], ["sh", "-c", AIDER_LAUNCHER]);
        assert_eq!(aider[4], AIDER_BRIDGE);
        assert_eq!(&aider[5..], ["--no-fancy-input", "--no-pretty", "--yes-always", "--model", "ollama_chat/qwen"]);
        assert_eq!(&plain[5..], ["--no-fancy-input", "--no-pretty"]);
        assert!(agent_argv(Agent::Aider, false, false, Some("--api-key=x".into()), None).is_err());
    }

    // 偽の aider を PATH に置き、ランチャーが shebang から Python を見つけて中継と引数を渡すことを確かめる
    #[cfg(unix)]
    #[test]
    fn aider_launcher_finds_the_python_of_aider() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("beckwell-aider-launcher-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("bin")).unwrap();
        std::fs::create_dir_all(dir.join("long path")).unwrap();
        let write_exec = |path: std::path::PathBuf, body: &str| {
            std::fs::write(&path, body).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        };
        // 「Python」は受け取った引数を出すだけのスクリプト
        let python = dir.join("long path/python");
        write_exec(python.clone(), "#!/bin/sh\nprintf '%s|' \"$0\" \"$@\"\n");
        let run = |aider_body: &str, env: Option<&str>| {
            write_exec(dir.join("bin/aider"), aider_body);
            let mut command = std::process::Command::new("sh");
            command
                .arg("-c")
                .arg(AIDER_LAUNCHER)
                .args(["aider-bridge", "BRIDGE", "--no-pretty"])
                .env("PATH", format!("{}:/usr/bin:/bin", dir.join("bin").display()))
                .env_remove("BECKWELL_AIDER_PYTHON");
            if let Some(value) = env {
                command.env("BECKWELL_AIDER_PYTHON", value);
            }
            let output = command.output().unwrap();
            (String::from_utf8_lossy(&output.stdout).to_string(), String::from_utf8_lossy(&output.stderr).to_string(), output.status.code())
        };
        let expected = format!("{}|-c|BRIDGE|--no-pretty|", python.display());

        // Act
        let trampoline = run(&format!("#!/bin/sh\n'''exec' '{}' \"$0\" \"$@\"\n' '''\nimport sys\n", python.display()), None);
        let override_env = run("#!/bin/sh\necho not python\n", Some(python.to_str().unwrap()));
        let unknown = run("#!/bin/sh\nexec something\n", None);
        std::fs::create_dir_all(dir.join("plain")).unwrap();
        let plain_python = dir.join("plain/python");
        write_exec(plain_python.clone(), "#!/bin/sh\nprintf '%s|' \"$0\" \"$@\"\n");
        let shebang = run(&format!("#!{}\nimport sys\n", plain_python.display()), None);
        let double_quoted = run(&format!("#!/bin/sh\n'''exec' \"{}\" \"$0\" \"$@\"\n' '''\n", python.display()), None);
        let bare = run(&format!("#!/bin/sh\n'''exec' {} \"$0\" \"$@\"\n' '''\n", plain_python.display()), None);
        // env 経由の shebang は PATH から探す
        write_exec(dir.join("bin/python3.99"), "#!/bin/sh\nprintf 'env|'; printf '%s|' \"$@\"\n");
        let env = run("#!/usr/bin/env python3.99\nimport sys\n", None);
        // pyenv の shim のような bash のラッパーは Python として動かさない (aider を import できる python3 も無い)
        let shim = run("#!/usr/bin/env bash\nexec pyenv exec aider \"$@\"\n", None);

        // Assert
        let plain_expected = format!("{}|-c|BRIDGE|--no-pretty|", plain_python.display());
        assert_eq!(shebang.0, plain_expected);
        assert_eq!(double_quoted.0, expected);
        assert_eq!(bare.0, plain_expected);
        assert_eq!(env.0, "env|-c|BRIDGE|--no-pretty|");
        assert_eq!(shim.2, Some(127));
        assert!(shim.1.contains("BECKWELL_AIDER_PYTHON"), "{}", shim.1);
        assert_eq!(trampoline.0, expected);
        assert_eq!(override_env.0, expected);
        assert_eq!(unknown.2, Some(127));
        assert!(unknown.1.contains("BECKWELL_AIDER_PYTHON"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn agent_argv_rejects_values_read_as_options() {
        // Arrange / Act / Assert
        assert!(agent_argv(Agent::Pi, false, false, Some("--api-key=x".into()), None).is_err());
        assert!(agent_argv(Agent::Claude, false, false, Some("-x".into()), None).is_err());
        assert!(agent_argv(Agent::Pi, false, false, None, Some("--fork".into())).is_err());
    }

    #[test]
    fn agent_argv_enables_claude_in_chrome_only_for_local_claude() {
        // Arrange / Act
        let local_claude = agent_argv(Agent::Claude, true, false, None, None).unwrap();
        let remote_claude = agent_argv(Agent::Claude, false, false, None, None).unwrap();
        let local_codex = agent_argv(Agent::Codex, true, false, None, None).unwrap();

        // Assert
        assert!(local_claude.contains(&"--chrome".to_string()));
        assert!(!remote_claude.contains(&"--chrome".to_string()));
        assert!(!local_codex.contains(&"--chrome".to_string()));
    }
}
