// Claude Code がディスクに残したセッションの記録 (<設定ディレクトリ>/projects/<作業ディレクトリ>/<セッション ID>.jsonl) を読む。
// 接続先の側で sh スクリプトを実行して読むので、リモートの接続先でも同じ経路になる。
// 記録の中身 (JSON) は解釈せず、スクリプトの出力をそのままフロントへ渡す
use std::io::Read;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

// ssh が繋がらない時などに、呼び出しを待たせ続けない
const READ_TIMEOUT: Duration = Duration::from_secs(20);

// 一覧に出すセッションの数。絞り込んで探せるよう、目で追える数より多く出す
const LIST_LIMIT: usize = 200;
// 題になる行の長さの上限。最後の入力が長文の貼り付けだった時などに、一覧の出力を膨らませない
const TITLE_LINE_LENGTH: usize = 4000;
// 1 セッションぶんを読む時の上限。貼り付けた画像などの巨大な行は捨て、最後の HISTORY_LINES 行だけを渡す
const HISTORY_LINE_LENGTH: usize = 60000;
const HISTORY_LINES: usize = 800;

// 作業ディレクトリに対応する記録のディレクトリを d に入れる。
// Claude Code は、作業ディレクトリの絶対パスの英数字以外を - に置き換えた名前を使う
#[cfg(not(windows))]
pub(crate) const PROJECT_DIRECTORY: &str =
    "d=\"${CLAUDE_CONFIG_DIR:-$HOME/.claude}/projects/$(pwd -P | sed 's/[^a-zA-Z0-9]/-/g')\"\n";

// Windows の手元では Git for Windows の sh で動く。Claude Code は Windows のパス (C:\Users\...) から名前を作るので、
// sh が見せる /c/Users/... ではなく pwd -W (C:/Users/...) を使う。接続先 (Unix) の sh は -W を知らないので pwd -P に戻る
#[cfg(windows)]
pub(crate) const PROJECT_DIRECTORY: &str =
    "d=\"${CLAUDE_CONFIG_DIR:-$HOME/.claude}/projects/$( (pwd -W 2>/dev/null || pwd -P) | sed 's/[^a-zA-Z0-9]/-/g')\"\n";

// セッション ID はファイル名と claude の引数に使うので、オプションやパスとして解釈される文字を通さない
pub fn check_session_id(id: &str) -> Result<(), String> {
    let valid = !id.is_empty()
        && id.len() <= 128
        && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        && !id.starts_with('-');
    if valid {
        Ok(())
    } else {
        Err(format!("Invalid session ID: {}", id))
    }
}

// 新しい順に、セッションごとに「@@session <ID> <更新時刻 (秒)>」の行と、タイトルになる行 (あるものだけ) を出す。
// タイトルの行は記録の途中に何度も現れるので、種類ごとに最後のものを取る。
// 記録は 1 つで数 MB になり、awk に丸ごと読ませると macOS では 1 秒に 15MB ほどしか進まないので、grep で先に絞る。
// grep は -a でテキストとして読ませ (NUL などがあると「Binary file matches」と出すだけで行を出さない)、
// LC_ALL=C で文字コードの検査をさせない (行の長さを数える awk は元のロケールのまま)
fn list_script() -> String {
    format!(
        concat!(
            "{}",
            "cd \"$d\" 2>/dev/null || exit 0\n",
            "ls -t | grep '\\.jsonl$' | head -n {} | while IFS= read -r f; do\n",
            "echo \"@@session ${{f%.jsonl}} $(date -r \"$f\" +%s 2>/dev/null)\"\n",
            "LC_ALL=C grep -a -E '^\\{{\"type\":\"(custom-title|ai-title|last-prompt)\"' \"$f\" | awk 'length($0) > {} {{next}} ",
            "/^\\{{\"type\":\"custom-title\"/{{c=$0}} /^\\{{\"type\":\"ai-title\"/{{a=$0}} /^\\{{\"type\":\"last-prompt\"/{{l=$0}} ",
            "END{{if(c)print c; if(a)print a; if(l)print l}}'\n",
            "done\n",
        ),
        PROJECT_DIRECTORY, LIST_LIMIT, TITLE_LINE_LENGTH,
    )
}

// 1 セッションの会話の行 (利用者とアシスタントのメッセージ) を出す
fn read_script(session_id: &str) -> Result<String, String> {
    check_session_id(session_id)?;
    Ok(format!(
        concat!(
            "{}",
            "f=\"$d/{}.jsonl\"\n",
            "[ -f \"$f\" ] || {{ echo \"Session not found: $f\" >&2; exit 1; }}\n",
            "awk 'length($0) <= {} && /\"type\":\"(user|assistant)\"/' \"$f\" | tail -n {}\n",
        ),
        PROJECT_DIRECTORY, session_id, HISTORY_LINE_LENGTH, HISTORY_LINES,
    ))
}

fn read_all(mut reader: impl Read + Send + 'static) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut buffer = Vec::new();
        let _ = reader.read_to_end(&mut buffer);
        buffer
    })
}

fn run(command: Command) -> Result<String, String> {
    run_with(command, None, READ_TIMEOUT, "read the sessions").map(|out| String::from_utf8_lossy(&out).into_owned())
}

// input があれば標準入力に流し込む。what はエラーの文に入れる、何をしようとしていたか
pub(crate) fn run_with(mut command: Command, input: Option<Vec<u8>>, timeout: Duration, what: &str) -> Result<Vec<u8>, String> {
    let mut child = command
        .stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Failed to {}: {}", what, e))?;
    // 出力がパイプの容量を超えると相手が止まるので、終了を待つ間も読み続ける
    let stdout = read_all(child.stdout.take().ok_or("Failed to open the pipes")?);
    let stderr = read_all(child.stderr.take().ok_or("Failed to open the pipes")?);
    // 書き込みも別のスレッドで行う (相手が読み終える前に出力を詰まらせると、互いに待ち合って止まる)
    let writer = match (input, child.stdin.take()) {
        (Some(input), Some(mut stdin)) => Some(std::thread::spawn(move || {
            use std::io::Write;
            // 閉じると相手に EOF が届く
            let _ = stdin.write_all(&input);
        })),
        _ => None,
    };

    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("Timed out trying to {}", what));
            }
        }
    };
    if let Some(writer) = writer {
        let _ = writer.join();
    }
    let stdout = stdout.join().unwrap_or_default();
    if !status.success() {
        let stderr = stderr.join().unwrap_or_default();
        let message = String::from_utf8_lossy(&stderr).trim().to_string();
        return Err(if message.is_empty() { format!("Failed to {} ({})", what, status) } else { message });
    }
    Ok(stdout)
}

// session_id が無ければ、その作業ディレクトリのセッションの一覧。あれば、そのセッションの会話。
// cwd の解釈は agent_start と同じ (同じ値を渡せば、エージェントが起動するディレクトリの記録を読む)
#[tauri::command]
pub async fn claude_sessions(
    target: Option<String>,
    cwd: Option<String>,
    session_id: Option<String>,
) -> Result<String, String> {
    let (target, _config) = super::resolve_target(target.as_deref())?;
    let cwd = crate::agent_process::resolve_cwd(&target, cwd)?;
    let script = match session_id {
        Some(id) => read_script(&id)?,
        None => list_script(),
    };
    let argv = ["sh".to_string(), "-c".to_string(), script];
    let command = crate::target::pipe_command(&target, cwd.as_deref(), &argv);
    tauri::async_runtime::spawn_blocking(move || run(command))
        .await
        .map_err(|e| e.to_string())?
}

// Windows の手元の sh (Git for Windows) が、Claude Code と同じ名前の記録のディレクトリを指すこと
#[cfg(all(test, windows))]
mod windows_tests {
    use super::*;

    #[test]
    fn project_directory_is_named_after_the_windows_path() {
        // Arrange
        let sh = crate::target::windows::resolve_program("sh");
        if !sh.is_file() {
            eprintln!("skipped: Git for Windows (sh) is not installed");
            return;
        }
        let work = std::env::temp_dir().join(format!("beckwell-sessions-win.dir-{}", std::process::id()));
        std::fs::create_dir_all(&work).unwrap();
        let work = crate::target::plain_path(work.canonicalize().unwrap());
        let encoded: String =
            work.to_str().unwrap().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();

        // Act
        let output = Command::new(sh)
            .arg("-c")
            .arg(format!("{}printf %s \"$d\"", PROJECT_DIRECTORY))
            .current_dir(&work)
            .env("CLAUDE_CONFIG_DIR", "/config")
            .output()
            .unwrap();

        // Assert: C:\Users\... は C--Users-... になる (/c/Users/... から作った -c-Users-... ではない)
        assert_eq!(String::from_utf8_lossy(&output.stdout), format!("/config/projects/{}", encoded));
        std::fs::remove_dir_all(&work).unwrap();
    }
}

// sh のスクリプトを Unix のパスの記録に対して動かすテストなので、Unix でだけ走らせる
#[cfg(all(test, unix))]
mod tests {
    use super::*;

    // 記録のディレクトリを持つ設定ディレクトリと、作業ディレクトリを作る
    fn fixture(name: &str) -> (std::path::PathBuf, std::path::PathBuf, std::path::PathBuf) {
        let root = std::env::temp_dir().join(format!("beckwell-sessions-{}-{}", name, std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let work = root.join("work.dir");
        std::fs::create_dir_all(&work).unwrap();
        // macOS の一時ディレクトリはシンボリックリンクの先にあるので、pwd -P と同じ形にしておく
        let work = std::fs::canonicalize(&work).unwrap();
        let encoded: String = work
            .to_str()
            .unwrap()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect();
        let config = root.join("config");
        let project = config.join("projects").join(encoded);
        std::fs::create_dir_all(&project).unwrap();
        (config, work, project)
    }

    fn run_script(script: &str, config: &std::path::Path, work: &std::path::Path) -> Result<String, String> {
        let mut command = Command::new("sh");
        command.arg("-c").arg(script).current_dir(work).env("CLAUDE_CONFIG_DIR", config);
        run(command)
    }

    #[test]
    fn list_script_prints_sessions_newest_first_with_last_titles() {
        // Arrange
        let (config, work, project) = fixture("list");
        std::fs::write(
            project.join("aaaa-1111.jsonl"),
            concat!(
                "{\"type\":\"ai-title\",\"aiTitle\":\"old\"}\n",
                // NUL のある記録 (書いている途中で落ちた時など) でも題を読む
                "{\"type\":\"mode\"}\0\n",
                "{\"parentUuid\":null,\"type\":\"user\",\"message\":{\"content\":\"{\\\"type\\\":\\\"ai-title\\\"}\"}}\n",
                "{\"type\":\"ai-title\",\"aiTitle\":\"new\"}\n",
                "{\"type\":\"last-prompt\",\"lastPrompt\":\"hello\"}\n",
                "{\"type\":\"last-prompt\",\"lastPrompt\":\"LONG\"}\n",
            )
            .replace("LONG", &"x".repeat(TITLE_LINE_LENGTH)),
        )
        .unwrap();
        std::fs::write(project.join("bbbb-2222.jsonl"), "{\"type\":\"mode\"}\n").unwrap();
        std::fs::write(project.join("notes.txt"), "not a session").unwrap();
        let old = std::time::SystemTime::now() - Duration::from_secs(3600);
        std::fs::File::options()
            .write(true)
            .open(project.join("bbbb-2222.jsonl"))
            .unwrap()
            .set_modified(old)
            .unwrap();

        // Act
        let output = run_script(&list_script(), &config, &work).unwrap();

        // Assert
        let lines: Vec<&str> = output.lines().collect();
        assert_eq!(lines.len(), 4, "{}", output);
        assert!(lines[0].starts_with("@@session aaaa-1111 "), "{}", output);
        assert!(lines[0].split(' ').nth(2).unwrap().parse::<u64>().is_ok(), "{}", output);
        assert_eq!(lines[1], "{\"type\":\"ai-title\",\"aiTitle\":\"new\"}");
        assert_eq!(lines[2], "{\"type\":\"last-prompt\",\"lastPrompt\":\"hello\"}");
        assert!(lines[3].starts_with("@@session bbbb-2222 "), "{}", output);
    }

    #[test]
    fn list_script_prints_nothing_without_records() {
        // Arrange
        let (config, work, project) = fixture("empty");
        std::fs::remove_dir_all(&project).unwrap();

        // Act
        let output = run_script(&list_script(), &config, &work).unwrap();

        // Assert
        assert_eq!(output, "");
    }

    #[test]
    fn read_script_prints_conversation_lines_and_drops_huge_ones() {
        // Arrange
        let (config, work, project) = fixture("read");
        let huge = format!("{{\"type\":\"user\",\"message\":\"{}\"}}", "x".repeat(HISTORY_LINE_LENGTH));
        std::fs::write(
            project.join("aaaa-1111.jsonl"),
            format!(
                "{}\n{}\n{}\n{}\n",
                "{\"type\":\"mode\"}",
                "{\"parentUuid\":null,\"type\":\"user\",\"message\":{\"content\":\"hi\"}}",
                huge,
                "{\"parentUuid\":\"a\",\"message\":{\"content\":[]},\"type\":\"assistant\"}",
            ),
        )
        .unwrap();

        // Act
        let output = run_script(&read_script("aaaa-1111").unwrap(), &config, &work).unwrap();

        // Assert
        assert_eq!(
            output,
            concat!(
                "{\"parentUuid\":null,\"type\":\"user\",\"message\":{\"content\":\"hi\"}}\n",
                "{\"parentUuid\":\"a\",\"message\":{\"content\":[]},\"type\":\"assistant\"}\n",
            )
        );
    }

    #[test]
    fn read_script_fails_for_missing_session() {
        // Arrange
        let (config, work, _project) = fixture("missing");

        // Act
        let result = run_script(&read_script("aaaa-1111").unwrap(), &config, &work);

        // Assert
        assert!(result.unwrap_err().starts_with("Session not found"));
    }

    #[test]
    fn session_ids_that_could_be_options_or_paths_are_rejected() {
        assert!(check_session_id("0451bf91-59ee-4176-8eb2-3fc97d838173").is_ok());
        for id in ["", "-x", "a/b", "../a", "a b", "a'b", "a$b"] {
            assert!(check_session_id(id).is_err(), "{}", id);
            assert!(read_script(id).is_err(), "{}", id);
        }
    }
}
