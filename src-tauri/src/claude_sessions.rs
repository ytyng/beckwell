// Reads the session records Claude Code left on disk (<config directory>/projects/<working
// directory>/<session ID>.jsonl). They are read by running an sh script on the target side, so
// remote targets take the same path. The record content (JSON) is not interpreted; the script's
// output is passed to the frontend as is
use std::io::Read;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

// So that calls don't keep waiting when ssh can't connect, for example
const READ_TIMEOUT: Duration = Duration::from_secs(20);
// A whole record can be tens of MB, and it may come over ssh
const FULL_READ_TIMEOUT: Duration = Duration::from_secs(60);

// The number of sessions shown in the list. More than can be followed by eye, so they can be found
// by filtering
const LIST_LIMIT: usize = 200;
// The maximum length of the line used as a title. Keeps the list output from growing when the last
// input was a long paste, for example
const TITLE_LINE_LENGTH: usize = 4000;
// The limits when reading one session, unless all of it is asked for. Huge lines such as pasted
// images are discarded, and only the last HISTORY_LINES lines are passed on
const HISTORY_LINE_LENGTH: usize = 60000;
const HISTORY_LINES: usize = 800;

// Puts the record directory for the working directory in d. Claude Code uses the absolute path of
// the working directory with every non-alphanumeric character replaced by -
#[cfg(not(windows))]
pub(crate) const PROJECT_DIRECTORY: &str =
    "d=\"${CLAUDE_CONFIG_DIR:-$HOME/.claude}/projects/$(pwd -P | sed 's/[^a-zA-Z0-9]/-/g')\"\n";

// On Windows locally it runs in Git for Windows' sh. Claude Code builds the name from the Windows
// path (C:\Users\...), so use pwd -W (C:/Users/...) rather than the /c/Users/... sh shows. The
// target's (Unix) sh doesn't know -W, so it falls back to pwd -P
#[cfg(windows)]
pub(crate) const PROJECT_DIRECTORY: &str =
    "d=\"${CLAUDE_CONFIG_DIR:-$HOME/.claude}/projects/$( (pwd -W 2>/dev/null || pwd -P) | sed 's/[^a-zA-Z0-9]/-/g')\"\n";

// Session IDs are used in file names and claude's arguments, so characters that could be read as
// options or paths are not let through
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

// Newest first, prints per session a line "@@session <ID> <modified time (seconds)>" and the lines
// that become the title (only those that exist). Title lines appear many times through a record, so
// the last one of each kind is taken. A record can be several MB, and having awk read it whole only
// gets through about 15MB per second on macOS, so grep narrows it down first. grep is made to read
// it as text with -a (with NUL and the like it only prints "Binary file matches" and no lines), and
// LC_ALL=C stops it from checking the encoding (the awk that counts line lengths keeps the original
// locale)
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

// Prints the conversation lines of one session (the user's and the assistant's messages). If the
// limits left some out, a line "@@omitted <older lines> <too long lines>" comes first
// (parseOmitted in the chat engine). full has no limits, and uses grep because awk is slow on big
// records (see list_script). NULs left by a crash would make the line unreadable as JSON
fn read_script(session_id: &str, full: bool) -> Result<String, String> {
    check_session_id(session_id)?;
    let print = if full {
        "LC_ALL=C grep -a -E '\"type\":\"(user|assistant)\"' || [ $? -eq 1 ]\n".to_string()
    } else {
        format!(
            concat!(
                "awk -v max={} '!/\"type\":\"(user|assistant)\"/{{next}} length($0) > {}{{long++; next}} {{line[n++ % max]=$0}} ",
                "END{{first=(n > max ? n - max : 0); if(first || long) print \"@@omitted \" first+0 \" \" long+0; ",
                "for(i=first; i<n; i++) print line[i % max]}}'\n",
            ),
            HISTORY_LINES, HISTORY_LINE_LENGTH,
        )
    };
    Ok(format!(
        concat!(
            "{}",
            "f=\"$d/{}.jsonl\"\n",
            "[ -r \"$f\" ] || {{ echo \"Session not found: $f\" >&2; exit 1; }}\n",
            "LC_ALL=C tr -d '\\000' <\"$f\" | {}",
        ),
        PROJECT_DIRECTORY, session_id, print,
    ))
}

fn read_all(mut reader: impl Read + Send + 'static) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut buffer = Vec::new();
        let _ = reader.read_to_end(&mut buffer);
        buffer
    })
}

fn run(command: Command, timeout: Duration) -> Result<String, String> {
    run_with(command, None, timeout, "read the sessions").map(|out| String::from_utf8_lossy(&out).into_owned())
}

// If input is given, feeds it to standard input. what goes in the error message: what we were
// trying to do
pub(crate) fn run_with(mut command: Command, input: Option<Vec<u8>>, timeout: Duration, what: &str) -> Result<Vec<u8>, String> {
    let mut child = command
        .stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Failed to {}: {}", what, e))?;
    // If the output exceeds the pipe's capacity the other side stalls, so keep reading while
    // waiting for the exit
    let stdout = read_all(child.stdout.take().ok_or("Failed to open the pipes")?);
    let stderr = read_all(child.stderr.take().ok_or("Failed to open the pipes")?);
    // Writing also happens on a separate thread (if output clogs before the other side finishes
    // reading, both wait on each other and stall)
    let writer = match (input, child.stdin.take()) {
        (Some(input), Some(mut stdin)) => Some(std::thread::spawn(move || {
            use std::io::Write;
            // Closing it delivers EOF to the other side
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

// Without session_id, the list of sessions for that working directory. With it, that session's
// conversation. cwd is interpreted the same as in agent_start (pass the same value and it reads the
// records of the directory the agent starts in). full reads the whole conversation, without the
// limits
#[tauri::command]
pub async fn claude_sessions(
    target: Option<String>,
    cwd: Option<String>,
    session_id: Option<String>,
    full: Option<bool>,
) -> Result<String, String> {
    let (target, _config) = super::resolve_target(target.as_deref())?;
    let cwd = crate::agent_process::resolve_cwd(&target, cwd)?;
    let full = full.unwrap_or(false);
    let timeout = if full { FULL_READ_TIMEOUT } else { READ_TIMEOUT };
    let script = match session_id {
        Some(id) => read_script(&id, full)?,
        None => list_script(),
    };
    let argv = ["sh".to_string(), "-c".to_string(), script];
    let command = crate::target::pipe_command(&target, cwd.as_deref(), &argv);
    tauri::async_runtime::spawn_blocking(move || run(command, timeout))
        .await
        .map_err(|e| e.to_string())?
}

// Windows' local sh (Git for Windows) points at the record directory with the same name as Claude
// Code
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

        // Assert: C:\Users\... becomes C--Users-... (not -c-Users-... built from /c/Users/...)
        assert_eq!(String::from_utf8_lossy(&output.stdout), format!("/config/projects/{}", encoded));
        std::fs::remove_dir_all(&work).unwrap();
    }
}

// These tests run the sh script against records under Unix paths, so they run only on Unix
#[cfg(all(test, unix))]
mod tests {
    use super::*;

    // Create a config directory holding the record directory, and a working directory
    fn fixture(name: &str) -> (std::path::PathBuf, std::path::PathBuf, std::path::PathBuf) {
        let root = std::env::temp_dir().join(format!("beckwell-sessions-{}-{}", name, std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let work = root.join("work.dir");
        std::fs::create_dir_all(&work).unwrap();
        // macOS's temporary directory sits behind a symbolic link, so put it in the same form as
        // pwd -P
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
        run(command, READ_TIMEOUT)
    }

    #[test]
    fn list_script_prints_sessions_newest_first_with_last_titles() {
        // Arrange
        let (config, work, project) = fixture("list");
        std::fs::write(
            project.join("aaaa-1111.jsonl"),
            concat!(
                "{\"type\":\"ai-title\",\"aiTitle\":\"old\"}\n",
                // Read the title even from a record that contains NUL (for example after crashing
                // mid-write)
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
        let output = run_script(&read_script("aaaa-1111", false).unwrap(), &config, &work).unwrap();

        // Assert
        assert_eq!(
            output,
            concat!(
                "@@omitted 0 1\n",
                "{\"parentUuid\":null,\"type\":\"user\",\"message\":{\"content\":\"hi\"}}\n",
                "{\"parentUuid\":\"a\",\"message\":{\"content\":[]},\"type\":\"assistant\"}\n",
            )
        );
    }

    #[test]
    fn read_script_tells_how_many_older_lines_it_left_out() {
        // Arrange
        let (config, work, project) = fixture("older");
        let record = |count: usize| -> Vec<String> {
            (0..count).map(|i| format!("{{\"type\":\"user\",\"message\":{{\"content\":\"{}\"}}}}", i)).collect()
        };
        let read = |lines: &[String]| {
            std::fs::write(project.join("aaaa-1111.jsonl"), lines.join("\n") + "\n").unwrap();
            run_script(&read_script("aaaa-1111", false).unwrap(), &config, &work).unwrap()
        };
        let fits = record(HISTORY_LINES);
        let longer = record(HISTORY_LINES + 3);

        // Act / Assert: the newest lines, in their order
        assert_eq!(read(&fits), fits.join("\n") + "\n");
        assert_eq!(read(&longer), format!("@@omitted 3 0\n{}\n", longer[3..].join("\n")));
    }

    #[test]
    fn read_script_prints_the_whole_conversation_when_asked() {
        // Arrange
        let (config, work, project) = fixture("full");
        let huge = format!("{{\"type\":\"user\",\"message\":\"{}\"}}", "x".repeat(HISTORY_LINE_LENGTH));
        let mut lines = vec![huge];
        lines.extend((0..HISTORY_LINES + 3).map(|i| format!("{{\"type\":\"assistant\",\"message\":\"日本語 {}\"}}", i)));
        let conversation = lines.join("\n") + "\n";
        std::fs::write(project.join("aaaa-1111.jsonl"), format!("{{\"type\":\"mode\"}}\n\0\0{}", conversation)).unwrap();
        std::fs::write(project.join("bbbb-2222.jsonl"), "{\"type\":\"mode\"}\n").unwrap();
        let read = |id: &str| run_script(&read_script(id, true).unwrap(), &config, &work);

        // Act / Assert
        assert_eq!(read("aaaa-1111").unwrap(), conversation);
        assert_eq!(read("bbbb-2222").unwrap(), "", "a record without a conversation is not an error");
        assert!(read("cccc-3333").unwrap_err().starts_with("Session not found"));
    }

    #[test]
    fn read_script_fails_for_missing_session() {
        // Arrange
        let (config, work, _project) = fixture("missing");

        // Act
        let result = run_script(&read_script("aaaa-1111", false).unwrap(), &config, &work);

        // Assert
        assert!(result.unwrap_err().starts_with("Session not found"));
    }

    #[test]
    fn session_ids_that_could_be_options_or_paths_are_rejected() {
        assert!(check_session_id("0451bf91-59ee-4176-8eb2-3fc97d838173").is_ok());
        for id in ["", "-x", "a/b", "../a", "a b", "a'b", "a$b"] {
            assert!(check_session_id(id).is_err(), "{}", id);
            assert!(read_script(id, false).is_err(), "{}", id);
        }
    }
}
