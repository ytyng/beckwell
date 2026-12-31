---
name: beckwell
description: Open tabs in Beckwell, a desktop app (macOS / Windows) for CLI coding agents, with the `beckwell` command - put a message in a new chat tab, send it right away with `--submit` so an agent (Claude Code, Codex, OpenCode) starts working in its own tab, choose the target (local, SSH, Kubernetes), label the tab with `--title` / `--summary`, and show an OS notification with `--notify`. Use when the user mentions Beckwell, or asks to open a tab, hand a task to another agent session, or start agent work from cron or a script. Not for developing Beckwell itself.
---

# Beckwell command line

Beckwell is a desktop app with one window and many tabs. A tab is a chat with a coding
agent (Claude Code, Codex, OpenCode) or a terminal, on this machine or on an SSH /
Kubernetes target. The `beckwell` command opens a new tab in the running app (it starts
the app if needed) and returns at once.

Full documentation: https://github.com/ytyng/beckwell

## Before you use it

```bash
command -v beckwell && beckwell --help
```

- No `beckwell` on macOS: ask the user to run the menu item Beckwell → Install beckwell
  CLI. It creates `/usr/local/bin/beckwell`.
- Use only the options that `--help` lists. `--submit` needs 0.55 or later, `--title`
  and `--summary` need 0.56 or later, `--notify` needs 0.57 or later, `--resume` and
  `--ask-permissions` need 0.66 or later, `--from-top` needs 0.67 or later. An older app stops with `Unknown argument`.

## Synopsis

```
beckwell [-p TEXT | -t] [-s] [--target NAME] [--mode chat|terminal]
         [--agent claude|codex|opencode|shell] [--title TEXT] [--summary TEXT]
         [--resume SESSION_ID [--from-top]] [--ask-permissions] [--notify] [DIRECTORY]
```

| Option | Meaning |
|---|---|
| `-p`, `--preset-message <TEXT>` | Open a new tab with TEXT in the message input. Not sent unless `--submit` is given |
| `-s`, `--submit` | Send the message as soon as the agent is ready. Chat tabs only. Needs a message |
| `-t`, `--new-tab` | Open a new tab with an empty input |
| `--target <NAME>` | Where the tab runs. Default `local`. Other names come from `targets[].name` in `~/.config/beckwell/config.yaml` |
| `--mode <chat\|terminal>` | Screen of the tab. Default `chat` |
| `--agent <claude\|codex\|opencode\|shell>` | What the tab starts. Default `claude`. `shell` needs `--mode terminal` |
| `--resume <SESSION_ID>` | Continue a past Claude Code or Codex session. Chat tabs only. `DIRECTORY` must be the directory the session was started in |
| `--from-top` | With `--resume`: load the whole conversation and show it from the beginning, not from the last message. Not with `--submit` |
| `--ask-permissions` | Ask before the agent changes anything, even on a target that skips permissions. Chat tabs of `claude` and `codex` |
| `--title <TEXT>` | Name shown on the tab. It stays until the user renames the tab |
| `--summary <TEXT>` | Summary of the tab (summary bar, tab tooltip, session list). It stays until the tab is closed |
| `--notify` | Show an OS notification when the tab opens: `--title` as its title, `--summary` as its text |
| `--license` | Print Beckwell's license and the third-party notices to stdout and exit. Opens no tab and does not contact the app. On Windows, redirect it (`beckwell.exe --license > licenses.txt`): the release build is a GUI program and shows no console output |
| `DIRECTORY` | Working directory of the tab. For the local target, a relative path is resolved from where you run the command. For other targets, an absolute path on the target. Without it, a new Claude or Codex chat is a project tab (see "Project tabs") |

A tab is opened only when `-p`, `-t`, `--resume`, `DIRECTORY` or a message on standard input is
given. With none of them, `beckwell` only brings the window to the front, and
`--target` / `--mode` / `--agent` / `--title` / `--summary` / `--notify` are ignored with
a warning.

## Recipes

Hand a task to a new agent tab and let it start (the usual way to delegate work):

```bash
beckwell --submit \
  --title "Update deps" \
  --summary "Updates the dependencies of my-project and opens a pull request" \
  -p "Update the dependencies, run the tests, and open a pull request." \
  ~/workspace/my-project
```

Long prompt from a file (standard input is read when `-p` and `-t` are absent):

```bash
beckwell --submit --title "Daily report" ~/workspace/my-project < prompt.md
```

Leave a draft for the user to read and send themselves:

```bash
beckwell -p "Review the open pull request" --title "PR review" ~/workspace/my-project
```

Another agent, a remote target, or a terminal:

```bash
beckwell --submit --agent codex -p "Fix the failing test" ~/workspace/my-project
beckwell -t --target amedeo --agent claude --title "amedeo"
beckwell -p "ls -la" --mode terminal --agent shell     # typed into the input area, not run
```

From cron (the PATH of cron has no `/usr/local/bin`; `%` is special in a crontab, so
keep the prompt in a file):

```
0 9 * * 1-5 /usr/local/bin/beckwell --submit --notify --title "Daily report" /Users/me/workspace/my-project < /Users/me/prompts/daily.md
```

## Title and summary

- `--title` is the tab's name. Tabs are narrow: keep it to about 20 characters and put
  the distinguishing word first. It is cut at 100 characters.
- `--summary` says what the tab is for, in one or two sentences. It is cut at 500
  characters.
- Both become one line (a line break turns into a space). A blank value counts as not
  given.
- Both are fixed: the automatic tab name and summary (`tabSummary` in the settings) do
  not replace them. The user can rename the tab by double-clicking it; the summary
  cannot be changed in the app.
- Give both when you open a tab for a task, so the user can tell the tabs apart.

## Project tabs

From 0.73, a new Claude or Codex chat opened without `DIRECTORY` or `--resume` is a project
tab (not on Kubernetes). The agent runs in `~/beckwell-projects` on the target, keeps a record
of the work there, can search past ones, and starts sub-agents in the folders it needs.

- Work in one known repository: give `DIRECTORY`. The tab is an ordinary chat in it.
- A question or a task that belongs to no single folder: leave `DIRECTORY` out, and write the
  absolute paths it concerns in the message.
- Older versions open an ordinary chat in `workingDirectory` instead.

## Notification

- Use `--notify` when nobody is watching the screen, such as from cron. Skip it when the
  user just asked you to open the tab.
- It tells the user that the tab opened. It does not report that the agent finished or is
  waiting for an answer.
- The message is never shown in it. Without `--summary`, the text is the agent, target and
  directory.
- On macOS the first use asks the user to allow notifications. If they are not allowed,
  nothing is shown and the exit code is still 0.

## What to know

- `--submit` starts an agent that acts on the user's machine. Use it when the user
  asked you to start the work. If they only asked for a tab, use `-p` so they send it.
- The command does not wait and returns nothing about the work. Exit code 0 only means
  the request reached the app; 2 means the arguments were refused (the reason is on
  standard error). To get a result back, tell the agent in the prompt where to write it
  (a file, a pull request, a comment).
- You cannot address, read, rename or close an existing tab. The command only opens new ones.
- The window comes to the front each time. The Mac must be logged in.
- In a script, always pass `-p` or `-t`. Without them the command reads standard input
  when it is a pipe or a file, and uses that as the message.
- `--submit` fails without a message (`-p` or standard input) and outside chat mode.
- Permission prompts and questions from the agent appear in the tab (marked `!`). The
  user answers them there. On a target with `skipPermissions: true`, Claude and Codex do
  not ask.
- `DIRECTORY` works for the local target only. For a remote target, set
  `workingDirectory` on the target in `config.yaml`.
- An unknown target, or an agent the target does not allow, is an error (exit code 2).
- The message, title and summary travel as arguments: about 1 MB in total.
- Windows: there is no installer for the CLI; pass the same arguments to `beckwell.exe`.
  Standard input is not read, `|` cannot appear in the message, title or summary, and
  refused arguments are only logged (no warning, no exit code 2).
