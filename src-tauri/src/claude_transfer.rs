// Moves a Claude Code session to another target (or another working directory). Only the session
// record (<config directory>/projects/<working directory>/<session ID>.jsonl) is moved, not the
// source code. Running claude --resume <ID> at the destination continues the conversation. So the
// user can judge whether the code state differs between the two sides, the git state of both sides
// (branch, HEAD, uncommitted changes) is returned
use crate::claude_sessions::{check_session_id, run_with, PROJECT_DIRECTORY};
use serde::Serialize;
use std::process::Command;
use std::time::Duration;

// For a long conversation a record can be tens of MB and is streamed over ssh, so wait longer than
// for reading the list
const TRANSFER_TIMEOUT: Duration = Duration::from_secs(120);

// The line that separates the git state from the record body in the source's output
const RECORD_MARKER: &str = "@@record\n";

// Prints the working directory's git state as "@@git <name> <value>" lines. Only "@@git none" if it
// is not under git
const GIT_STATE: &str = concat!(
    "if git rev-parse --is-inside-work-tree >/dev/null 2>&1; then\n",
    "echo \"@@git branch $(git rev-parse --abbrev-ref HEAD 2>/dev/null)\"\n",
    "echo \"@@git head $(git rev-parse HEAD 2>/dev/null)\"\n",
    "echo \"@@git changes $(git status --porcelain 2>/dev/null | wc -l | tr -d ' ')\"\n",
    "echo \"@@git unpushed $(git rev-list --count '@{u}..HEAD' 2>/dev/null)\"\n",
    "else\n",
    "echo '@@git none'\n",
    "fi\n",
);

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitState {
    branch: String,
    head: String,
    // Uncommitted changes (the line count of git status --porcelain, including untracked files)
    changes: u32,
    // The number of commits not pushed to the upstream branch. None if there is no upstream
    unpushed: Option<u32>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferResult {
    // None when not under git
    source: Option<GitState>,
    destination: Option<GitState>,
    bytes: usize,
}

// Source: fail if there is no record; after the git state, print the marker line and the record
// body
fn source_script(session_id: &str) -> Result<String, String> {
    check_session_id(session_id)?;
    Ok(format!(
        concat!(
            "{}",
            "f=\"$d/{}.jsonl\"\n",
            "[ -f \"$f\" ] || {{ echo \"Session not found: $f\" >&2; exit 1; }}\n",
            "{}",
            "printf '{}'\n",
            "cat \"$f\"\n",
        ),
        PROJECT_DIRECTORY,
        session_id,
        GIT_STATE,
        RECORD_MARKER.replace('\n', "\\n"),
    ))
}

// Destination: write standard input to a temporary file, and if the size matches, put it in place
// as the record. If a record with the same ID already exists (when it went there and came back),
// keep it as .bak before overwriting. The list picks up only names ending in .jsonl, so the
// temporary file and .bak don't show in the list
fn destination_script(session_id: &str, bytes: usize) -> Result<String, String> {
    check_session_id(session_id)?;
    Ok(format!(
        concat!(
            "{project}",
            "mkdir -p \"$d\" || exit 1\n",
            "f=\"$d/{id}.jsonl\"\n",
            "t=\"$d/.{id}.jsonl.beckwell-$$\"\n",
            "(umask 077; cat > \"$t\") || {{ rm -f \"$t\"; exit 1; }}\n",
            "n=$(wc -c < \"$t\" | tr -d ' ')\n",
            "if [ \"$n\" != {bytes} ]; then rm -f \"$t\"; echo \"Received $n of {bytes} bytes\" >&2; exit 1; fi\n",
            "if [ -f \"$f\" ]; then cp -p \"$f\" \"$f.bak\" || {{ rm -f \"$t\"; exit 1; }}; fi\n",
            "mv -f \"$t\" \"$f\" || {{ rm -f \"$t\"; exit 1; }}\n",
            "{git}",
        ),
        project = PROJECT_DIRECTORY,
        id = session_id,
        bytes = bytes,
        git = GIT_STATE,
    ))
}

fn parse_git_state(output: &str) -> Option<GitState> {
    let mut state = GitState {
        branch: String::new(),
        head: String::new(),
        changes: 0,
        unpushed: None,
    };
    let mut found = false;
    for line in output.lines() {
        let Some(rest) = line.strip_prefix("@@git ") else {
            continue;
        };
        let (name, value) = rest.split_once(' ').unwrap_or((rest, ""));
        match name {
            "none" => return None,
            "branch" => state.branch = value.to_string(),
            "head" => state.head = value.to_string(),
            "changes" => state.changes = value.parse().unwrap_or(0),
            "unpushed" => state.unpushed = value.parse().ok(),
            _ => continue,
        }
        found = true;
    }
    found.then_some(state)
}

// Splits the source's output into the git state and the record body
fn split_source_output(output: &[u8]) -> Result<(Option<GitState>, &[u8]), String> {
    // Only treat it as the marker at the start of a line (so a branch name containing the same
    // characters isn't mistaken for it)
    let marker = RECORD_MARKER.as_bytes();
    let position = (0..output.len())
        .find(|&i| (i == 0 || output[i - 1] == b'\n') && output[i..].starts_with(marker))
        .ok_or("Unexpected output while reading the session")?;
    let head = String::from_utf8_lossy(&output[..position]);
    Ok((parse_git_state(&head), &output[position + marker.len()..]))
}

fn script_command(target: &crate::target::Target, cwd: Option<&str>, script: String) -> Command {
    let argv = ["sh".to_string(), "-c".to_string(), script];
    crate::target::pipe_command(target, cwd, &argv)
}

// from_* are the current tab's target and working directory, to_* are the destination. cwd is
// interpreted the same as in agent_start
#[tauri::command]
pub async fn claude_session_transfer(
    session_id: String,
    from_target: Option<String>,
    from_cwd: Option<String>,
    to_target: Option<String>,
    to_cwd: Option<String>,
) -> Result<TransferResult, String> {
    let (from, _config) = super::resolve_target(from_target.as_deref())?;
    let (to, _config) = super::resolve_target(to_target.as_deref())?;
    to.check_agent(crate::target::Agent::Claude)?;
    let from_cwd = crate::agent_process::resolve_cwd(&from, from_cwd)?;
    let to_cwd = crate::agent_process::resolve_cwd(&to, to_cwd)?;
    let read = script_command(&from, from_cwd.as_deref(), source_script(&session_id)?);

    tauri::async_runtime::spawn_blocking(move || {
        let output = run_with(read, None, TRANSFER_TIMEOUT, "read the session")?;
        let (source, record) = split_source_output(&output)?;
        let bytes = record.len();
        let write = script_command(
            &to,
            to_cwd.as_deref(),
            destination_script(&session_id, bytes)?,
        );
        let output = run_with(
            write,
            Some(record.to_vec()),
            TRANSFER_TIMEOUT,
            "write the session",
        )?;
        let destination = parse_git_state(&String::from_utf8_lossy(&output));
        Ok(TransferResult {
            source,
            destination,
            bytes,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

// These tests use sh scripts and Unix files (symlinks, FIFOs, permissions), so they run only on
// Unix
#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};

    fn encoded(path: &Path) -> String {
        path.to_str()
            .unwrap()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect()
    }

    // Create a config directory and the source and destination working directories
    fn fixture(name: &str) -> (PathBuf, PathBuf, PathBuf) {
        let root =
            std::env::temp_dir().join(format!("beckwell-transfer-{}-{}", name, std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let from = root.join("from");
        let to = root.join("to dir");
        std::fs::create_dir_all(&from).unwrap();
        std::fs::create_dir_all(&to).unwrap();
        // macOS's temporary directory sits behind a symbolic link, so put it in the same form as
        // pwd -P
        let from = std::fs::canonicalize(&from).unwrap();
        let to = std::fs::canonicalize(&to).unwrap();
        let config = root.join("config");
        std::fs::create_dir_all(config.join("projects").join(encoded(&from))).unwrap();
        (config, from, to)
    }

    fn run_script(
        script: String,
        config: &Path,
        work: &Path,
        input: Option<Vec<u8>>,
    ) -> Result<Vec<u8>, String> {
        let mut command = Command::new("sh");
        command
            .arg("-c")
            .arg(script)
            .current_dir(work)
            .env("CLAUDE_CONFIG_DIR", config);
        run_with(command, input, TRANSFER_TIMEOUT, "test")
    }

    fn git(dir: &Path, args: &[&str]) {
        let status = Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@example.com")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@example.com")
            .status()
            .unwrap();
        assert!(status.success(), "git {:?}", args);
    }

    #[test]
    fn moves_the_record_to_the_project_directory_of_the_destination() {
        // Arrange
        let (config, from, to) = fixture("move");
        let record =
            "{\"type\":\"user\",\"message\":{\"content\":\"hi\"}}\n{\"type\":\"assistant\"}\n";
        let source_file = config
            .join("projects")
            .join(encoded(&from))
            .join("aaaa-1111.jsonl");
        std::fs::write(&source_file, record).unwrap();

        // Act
        let output = run_script(source_script("aaaa-1111").unwrap(), &config, &from, None).unwrap();
        let (source, body) = split_source_output(&output).unwrap();
        let written = run_script(
            destination_script("aaaa-1111", body.len()).unwrap(),
            &config,
            &to,
            Some(body.to_vec()),
        );

        // Assert
        assert_eq!(source, None);
        assert!(written.is_ok(), "{:?}", written);
        let moved = config
            .join("projects")
            .join(encoded(&to))
            .join("aaaa-1111.jsonl");
        assert_eq!(std::fs::read_to_string(moved).unwrap(), record);
        // The source's record is not deleted
        assert_eq!(std::fs::read_to_string(source_file).unwrap(), record);
    }

    #[test]
    fn keeps_a_backup_when_the_destination_already_has_the_session() {
        // Arrange
        let (config, _from, to) = fixture("backup");
        let project = config.join("projects").join(encoded(&to));
        std::fs::create_dir_all(&project).unwrap();
        std::fs::write(project.join("aaaa-1111.jsonl"), "old\n").unwrap();

        // Act
        let result = run_script(
            destination_script("aaaa-1111", 4).unwrap(),
            &config,
            &to,
            Some(b"new\n".to_vec()),
        );

        // Assert
        assert!(result.is_ok(), "{:?}", result);
        assert_eq!(
            std::fs::read_to_string(project.join("aaaa-1111.jsonl")).unwrap(),
            "new\n"
        );
        assert_eq!(
            std::fs::read_to_string(project.join("aaaa-1111.jsonl.bak")).unwrap(),
            "old\n"
        );
    }

    #[test]
    fn rejects_a_truncated_record_and_leaves_the_destination_untouched() {
        // Arrange
        let (config, _from, to) = fixture("truncated");
        let project = config.join("projects").join(encoded(&to));
        std::fs::create_dir_all(&project).unwrap();
        std::fs::write(project.join("aaaa-1111.jsonl"), "old\n").unwrap();

        // Act
        let result = run_script(
            destination_script("aaaa-1111", 100).unwrap(),
            &config,
            &to,
            Some(b"new\n".to_vec()),
        );

        // Assert
        assert!(result.unwrap_err().contains("Received 4 of 100 bytes"));
        let names: Vec<String> = std::fs::read_dir(&project)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec!["aaaa-1111.jsonl"]);
        assert_eq!(
            std::fs::read_to_string(project.join("aaaa-1111.jsonl")).unwrap(),
            "old\n"
        );
    }

    #[test]
    fn fails_when_the_session_does_not_exist() {
        // Arrange
        let (config, from, _to) = fixture("missing");

        // Act
        let result = run_script(source_script("aaaa-1111").unwrap(), &config, &from, None);

        // Assert
        assert!(result.unwrap_err().starts_with("Session not found"));
    }

    #[test]
    fn reports_the_git_state_of_the_working_directory() {
        // Arrange
        let (config, from, _to) = fixture("git");
        git(&from, &["init", "-q", "-b", "work"]);
        std::fs::write(from.join("a.txt"), "a").unwrap();
        git(&from, &["add", "a.txt"]);
        git(&from, &["commit", "-q", "-m", "first"]);
        std::fs::write(from.join("a.txt"), "changed").unwrap();
        std::fs::write(from.join("b.txt"), "new").unwrap();
        std::fs::write(
            config
                .join("projects")
                .join(encoded(&from))
                .join("aaaa-1111.jsonl"),
            "{}\n",
        )
        .unwrap();

        // Act
        let output = run_script(source_script("aaaa-1111").unwrap(), &config, &from, None).unwrap();
        let (source, body) = split_source_output(&output).unwrap();

        // Assert
        let source = source.unwrap();
        assert_eq!(source.branch, "work");
        assert_eq!(source.head.len(), 40);
        assert_eq!(source.changes, 2);
        assert_eq!(source.unpushed, None);
        assert_eq!(body, b"{}\n");
    }

    #[test]
    fn parses_the_git_state_lines() {
        let state = parse_git_state(
            "noise\n@@git branch main\n@@git head abc\n@@git changes 3\n@@git unpushed 1\n",
        );
        assert_eq!(
            state,
            Some(GitState {
                branch: "main".into(),
                head: "abc".into(),
                changes: 3,
                unpushed: Some(1)
            })
        );
        assert_eq!(parse_git_state("@@git none\n"), None);
        assert_eq!(parse_git_state(""), None);
        assert_eq!(
            parse_git_state("@@git branch main\n@@git unpushed \n")
                .unwrap()
                .unpushed,
            None
        );
    }

    #[test]
    fn the_marker_is_only_recognized_at_the_start_of_a_line() {
        let (state, body) =
            split_source_output(b"@@git branch x@@record\n@@record\n@@record\nbody").unwrap();
        assert_eq!(state.unwrap().branch, "x@@record");
        assert_eq!(body, b"@@record\nbody");
    }

    #[test]
    fn session_ids_that_could_be_options_or_paths_are_rejected() {
        for id in ["", "-x", "a/b", "../a", "a b", "a'b"] {
            assert!(source_script(id).is_err(), "{}", id);
            assert!(destination_script(id, 0).is_err(), "{}", id);
        }
    }
}
