# Beckwell

A Tauri application that makes CLI agents such as Claude Code easier to use.

The name comes from "at one's beck and call".

## Overview

This app aims for a user experience like Claude Desktop, and makes chatting with CLI agents such as Claude Code comfortable. It has a single window, and each tab is either a "chat" or a "terminal".

## Features

- **Chat tab**: a chat screen that talks to Claude Code, Codex and OpenCode in JSON, without going through a terminal
- **Terminal tab**: an xterm.js terminal (WebGL rendering, Nerd Font support) and an ACE editor input area. Command + Enter sends the input to the terminal
- **Multiple tabs**: chats and terminals side by side in the same tab bar
- **Tool panes**: files, a file preview with a Markdown editor, a terminal, the sub-agents and the background processes, in panes around the chat
- **Remote targets**: open chats and terminals on an SSH server or inside a Kubernetes deployment
- **Persistent sessions**: keep Claude on an SSH target running even when the connection drops or the tab is closed, and reconnect later to continue
- **Cmd + click to open links**: opens URLs in the terminal in the default browser
- **Dark theme**: no white flash at startup
- **Modern UI with Tailwind CSS 4**
- **Single instance**: prevents multiple launches and brings the existing window to the front
- **Check for Updates…**: in the app menu. Never checks by itself; when a new version is available it asks before downloading, says which agents and terminals restarting would stop, and reopens the tabs after the restart
- **Command line**: `beckwell -p "message"` opens a tab with the message in the input box. With `--submit` it sends it right away to start the work (from cron, for example). `--title` / `--summary` set the tab's name and summary, and `--notify` shows an OS notification
- **Dynamic resizing**: the terminal size adjusts automatically with ResizeObserver

## Supported OS

Runs on macOS (Intel / Apple Silicon) and Windows (x64). The Windows version is an unsigned NSIS installer (`Beckwell_<version>_x64-setup.exe`) and installs per user (`%LOCALAPPDATA%\Beckwell`).

### Differences on Windows

- **Starting agents**: `claude` / `codex` / `opencode` for chat tabs, and `ssh` / `kubectl` for remote targets, are started directly from PATH (and `%USERPROFILE%\.local\bin`) (`.exe`, and the `.cmd` that npm installs). They do not go through a login shell. The Claude Code bundled with Claude Desktop is not on PATH, so install Claude Code separately
- **Features that need Git for Windows**: the list and continuation of past local Claude sessions, and Move…, read the records with Git for Windows' `sh` (looked up on PATH or in the default install location)
- **Terminal tab**: the local shell is PowerShell 7 (`pwsh`), or Windows PowerShell if it is not there. `startupCommand` is typed into that shell
- **Keys**: New Tab is Ctrl+Shift+T, New Terminal Tab is Ctrl+Shift+N, Show/Hide Terminal Pane is Ctrl+Shift+D, and Close Tab is Ctrl+Shift+W (the shell uses Ctrl+T / Ctrl+D / Ctrl+W). For the rest, read macOS's Cmd as Ctrl
- **The window's close button**: minimizes instead of hiding the app. Quit with Beckwell → Quit in the menu
- **Configuration file**: `%USERPROFILE%\.config\beckwell\config.yaml`
- **Command line**: there is no Install beckwell CLI. Pass the same arguments directly to `beckwell.exe`. Standard input is not read. Messages, tab names and summaries containing `|` cannot be passed (arguments are split at `|` when passed to the running app)

Not available on Windows:

- Showing and switching Claude's sandbox (Claude Code's sandbox does not exist on Windows). The `claude-code` provider for tab names and summaries is also unavailable, because it is started with the sandbox required (unverified). The `fm` provider is macOS only
- The op-bridge reverse tunnel (`opBridge` is ignored)
- Opening the terminal pane in "the directory the shell is currently in" (it opens in the directory the tab was opened in). Tab restore also goes back to the directory the tab was opened in, not where the shell `cd`'d to
- Recording Objective-C exceptions (`exceptions.log`)

## Tech stack

### Frontend
- **SvelteKit 5**: frontend framework
- **Tailwind CSS 4**: styling
- **xterm.js 5.5.0**: terminal emulator
  - WebGL Addon: fast rendering
  - Unicode11 Addon: Unicode 11 support
  - Web Links Addon: URL detection
- **ACE Editor**: code editor
  - Markdown mode
  - Monokai theme
  - VSCode key bindings

### Backend
- **Tauri 2.0**: desktop app framework
- **Rust**: shell backend implementation
- **portable-pty**: PTY (pseudo-terminal) implementation

## Development setup

### Requirements
- Node.js (v22.12 or later)
- Rust (latest)
- RobotoMono Nerd Font (the font files are included in static/fonts/)

### Install

```bash
# Fetch the chat engine (the git submodule vendor/beckwell-ai-chat)
git submodule update --init

# Install dependencies
pnpm install

# Start the development server
pnpm tauri dev
```

### Build

```bash
# Production build
pnpm tauri build

# Windows installer (written to src-tauri/target/release/bundle/nsis/)
pnpm tauri build --bundles nsis
```

For the `.app` you use day to day, `pnpm local-deploy` builds, signs, notarizes with Apple and staples it, then puts it in `/Applications` (requires a Developer ID certificate). Its location changes, so redo Install beckwell CLI from the menu.

### Tests

```bash
pnpm test                    # frontend unit tests (vitest)
cd src-tauri && cargo test   # Rust unit tests
```

### Release

Bump `version` in `src-tauri/tauri.conf.json` and land it on main, and GitHub Actions (`.github/workflows/release.yml`) builds a universal macOS `.dmg` (signed with Developer ID and notarized, both the `.app` and the `.dmg`) and a Windows NSIS installer (`.exe`, unsigned) and publishes them to a GitHub Release. The tests (svelte-check / vitest / cargo test) run on both macOS and Windows. Set `version` in `package.json` and `src-tauri/Cargo.toml` to the same value too. A push that does not change the version does nothing.

The repository Secrets need the following 8. If even one is missing, the release fails before creating the draft. After registering them, re-run the Release workflow from Actions with `Run workflow` (workflow_dispatch).

| Secret | Contents |
|---|---|
| `APPLE_CERTIFICATE` | base64 of the `.p12` exported from the Developer ID Application certificate (including the private key) |
| `APPLE_CERTIFICATE_PASSWORD` | The password used when exporting the `.p12` |
| `APPLE_SIGNING_IDENTITY` | The identity used for signing (e.g. `Developer ID Application: Cyberneura K.K. (2YN5TLNQ9J)`) |
| `APPLE_ID` | The email address of the Apple ID used for notarization |
| `APPLE_PASSWORD` | An app-specific password for that Apple ID (issued at appleid.apple.com) |
| `APPLE_TEAM_ID` | Team ID (e.g. `2YN5TLNQ9J`) |
| `TAURI_SIGNING_PRIVATE_KEY` | The updater's private key (`pnpm tauri signer generate`). Kept in 1Password: losing it means installed apps can no longer be updated |
| `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | The password of that key |

The Release also carries the signed update files (`Beckwell.app.tar.gz`, the `.exe`, their `.sig`s) and `latest.json`, which Check for Updates… reads.

## Project structure

```
beckwell/
├── src/                      # Frontend source code
│   ├── routes/              # SvelteKit routes
│   │   ├── +page.svelte    # Main page (tabs, tool panes, input area for terminals)
│   │   ├── preview/        # A window that shows one file
│   │   └── +layout.svelte  # Layout
│   ├── lib/
│   │   ├── ChatTab.svelte       # The screen of one chat tab
│   │   ├── chat/                # Per-agent protocol handling (Claude / Codex), Markdown rendering
│   │   ├── NewTab.svelte        # The new tab screen
│   │   ├── tab-spec.ts          # What is chosen on a new tab
│   │   ├── terminal-session.ts  # The xterm of one terminal tab
│   │   ├── tool-panes.ts        # Layout of the panes of a tab
│   │   ├── panes/               # The tool bar and the frame and small lists of the panes
│   │   ├── projects/            # Project tabs: tools, sub-agents, file list, file preview
│   │   ├── SideTerminal.svelte  # The terminal pane
│   │   └── show-window.ts       # Showing the window after the first render
│   └── app.css             # Global styles
├── src-tauri/               # Tauri (Rust) source code
│   ├── src/
│   │   ├── lib.rs          # PTY session management, menu, settings
│   │   ├── cli.rs          # Command-line argument parsing and CLI installation
│   │   ├── crash_log.rs    # Recording why the app crashed (panics and Objective-C exceptions)
│   │   ├── agent_process.rs  # Child process management for chat tab agents
│   │   ├── claude_sessions.rs  # Reading Claude Code's past session records
│   │   ├── claude_transfer.rs  # Moving a Claude Code session record to another target
│   │   ├── claude_sandbox.rs   # Reading and writing Claude Code's sandbox setting
│   │   ├── persistent_session.rs  # Relaying persistent sessions that run detached on the target
│   │   └── target.rs         # Building commands for targets (SSH / Kubernetes)
│   ├── Cargo.toml          # Rust dependencies
│   └── tauri.conf.json     # Tauri configuration
├── static/                  # Static files
│   └── fonts/              # Font files
├── skills/beckwell/         # Skill that teaches AI agents how to use the command line
└── package.json            # Node.js dependencies
```

## Usage

At startup, the app reopens the tabs that were open when it last quit (see "Tab restore"). If no tabs were open, one local Claude project tab opens (configurable with `startupTab`).

### New tab

⌘T (or the `+` at the right end of the tab bar) shows a screen for choosing what to open.

| Item | Choices |
|---|---|
| Target | `local`, and the targets written in `targets` in the configuration file |
| Mode | Chat / Terminal |
| Agent | Claude / Codex / OpenCode / Shell (Shell is Terminal only) |
| Session | Project / Simple-agent / Persistent (Project is only for Chat with Claude or Codex, not on Kubernetes; Persistent is only for Claude in Chat on an SSH target; see below) |

Choose the item with ↑↓ and the choice with ←→, and open with Enter. The previous choice is the default.

The `>_` at the right end of the tab bar (⌘⇧T) opens a local shell terminal tab right away.

### Tabs

| Key | Action |
|---|---|
| ⌘T | New tab (the choice screen) |
| ⌘⇧T | New terminal tab (local shell) |
| ⌘D | Show / hide the terminal pane of the tab (Ctrl+Shift+D on Windows) |
| ⌘W | Close the tab (hides the app when there are no tabs). If the chat tab's input box has unsent text, asks before closing |
| ⌘⇧] / ⌘⇧[ | Next / previous tab |
| ⌘1–8 | The tab with that number (sub-agents shown as dots have none) |
| ⌘9 | The last tab that is not a dot |

Closing the last tab does not quit the app; it shows a screen with no tabs. Quit with ⌘Q.

Tabs can be dragged to before or after another tab (dropping on the left half of a tab puts it before, the right half after). Press Esc while dragging to cancel. The numbers (⌘1–9) and the order in which tabs are reopened at the next launch follow this order.

The tab bar can be put on the left with `tabPosition` in the configuration file, or in **Settings…**:

- `top` (default): above the tab contents
- `left`: a list on the left, 200px wide. Dropping on the upper half of a tab puts the dragged one before it, the lower half after
- `responsive`: on the top, and on the left while there are too many tabs for the width of the window. It moves when less than 100px is left per tab (a window 1000px wide: from the 10th tab), because names can no longer be read well before the bar starts to scroll. It returns to the top when there is room for one more tab. The tab contents get 200px narrower on the left, so split panes can change at that moment too

### Reading long replies

The conversation scrolls to new output only until the first line of the newest reply reaches the top, so a reply longer than the screen can be read from its beginning.

- If you scroll down to read on, the next reply does not pull you away. Scrolling to the end follows the output again
- When a permission request or a question arrives below the screen, a "Waiting for your answer ↓" button appears above the input field. Clicking it goes there

### Notifications

When a reply ends, or a permission request or a question arrives, in a chat tab you are not looking at (the Beckwell window is not in front, or the tab is not in a pane on screen), an OS notification shows the tab's name with `Finished` or `Waiting for your answer`. The conversation and the command to be permitted are not shown.

- Clicking the notification opens the tab. On Windows this works while the banner is on screen, not from the notification center
- Notifications stay in the notification center and appear on the lock screen. Only the tab's name is in them, but an automatic name (`tabSummary`) is made from the conversation
- Nothing is shown when you stopped the reply yourself, while queued instructions are still being sent, or for what already happened before a session was resumed or reconnected
- Turn each of them off in **Settings…**, or with `notifications` in the configuration file
- On macOS, the OS asks for notification permission the first time. Until it is allowed, nothing appears (change it in System Settings → Notifications → Beckwell; banners do not appear during a Focus mode either)

### Tool panes

The row of buttons above a tab shows and hides its tool panes. They are placed around the chat (or the terminal of a terminal tab), and the window never changes its size for them.

| Pane | What it shows | In |
|---|---|---|
| Files | The files of the project. In any other chat, those of the folder the agent works in, with its subfolders | Chat tabs |
| Preview | The chosen file. Markdown can be edited | Chat tabs |
| Terminal | A shell in the tab's directory (see "Terminal pane") | Chat and terminal tabs |
| Sub-agents | The sub-agents and their state. Click one to go to its tab | Project tabs |
| Background processes | The background tasks Claude Code is running | Chat tabs |

- When the window gets wider than 1200px, the terminal pane opens in the chat tabs that show only the chat. With any other pane already open, nothing changes. No other pane opens because of the width, and none closes when the window gets narrower. Change the width in **Settings…** or with `toolPanes` (0: never)
- **Files** works the same in every chat tab, also on SSH and Kubernetes targets (see "Project tabs" for the previews and the menu). In a chat that is not a project it starts at the folder the agent was started in and does not go above it. Symlinks are not listed
- Which panes are open is kept per tab, and restored with the tab
- Drag a bar between panes to change their sizes. Drag the header of a pane to move it: near the left or right edge of another pane to put it beside that one, or to its upper or lower half to stack them (up to 3). Esc cancels either. All tabs share one layout, and it is remembered

### Split panes

Tabs can be shown side by side. This is off by default: set the widths and heights from which to split in **Settings…** or with `panes`. Each value the width of the tab area (with the tool panes) goes past adds a column, and each value the height goes past adds a row (up to 3 values each, so up to 4 x 4). The tool panes shown are those of the focused tab.

- While split, the tab bar draws the tabs in groups. A group holds up to one tab per pane. Clicking a tab shows its group and focuses that pane. The frame of the visible group and the frame of the focused pane are blue
- A group's tabs fill the panes from left to right, starting at the top row. Unused panes stay empty (tabs of other groups are not brought in). Clicking an empty pane opens a new tab screen in that group
- Drag a tab before or after another tab to reorder it or move it to another group. If a group exceeds the pane count, its last tab starts a new group immediately to its right
- When the number of panes changes, the tabs are regrouped in tab bar order, and the focused tab stays visible
- A tab opened with ⌘T and the like joins the visible group if it has room, or starts a new group at the right end of the tab bar
- Closing a tab shifts the rest of its group toward the top left. Closing the last tab of the visible group moves to a neighboring group
- ⌘⌥ + arrow keys (Alt + arrow keys on Windows) move between panes (only while split; with a single pane the keys go to the input field or the shell as before)
- A terminal tab's pane keeps room for the input area at the bottom. The input area appears in the focused terminal pane
- Dropping a file focuses the pane where it is dropped, then the file goes into that tab (the focus does not move while dragging)

### Unsent messages

Text written in a chat tab's input box but not sent yet is kept as follows.

- Trying to close a chat tab that has unsent text with ⌘W or the tab's × asks first (Esc or Cancel goes back)
- Even if you close it, the text is kept per target, and comes back in the input box of the next chat tab opened on the same target (one opened from the new tab screen, or the startup tab). Up to the newest 30 per target
- Unsent text in open tabs is recorded each time it changes. Even if the app quits unexpectedly, at the next launch it comes back in the reopened tab, or in the first chat tab opened on the same target (this works with `restoreTabs: false` too)

The records are stored in plain text in the app's WebView storage (localStorage), separately per configuration file. When they could not be saved, the confirmation before closing says so. The terminal tab's input area is not covered (drafts of open tabs come back through "Tab restore").

### Tab restore

The state of the open tabs is written to `~/.config/beckwell/tabs.json` (the same directory as the configuration file) each time it changes, and the tabs are reopened at the next launch.

| Tab | What comes back |
|---|---|
| Chat | Target, agent, the `cwd` field, the continuation of the conversation (Claude uses `--resume`, Codex `thread/resume`; persistent sessions reconnect), model, the input box draft |
| Terminal | Target, what to start, working directory (locally, where the shell `cd`'d to), the input area draft |
| Both | Tab order, the front tab, tab names and summaries given by the LLM, the tool panes you opened or closed (and the directory of the terminal pane) |

The size of the window at quit is kept too, in `window.json` in the same directory (also with `restoreTabs: false`). It is made smaller when it does not fit the screen. The position is not kept, and neither is full screen or, on Windows, a maximized window: the size before that is used.

A terminal tab just opens a new shell; the screen output and running programs do not come back (a terminal tab that starts Claude / Codex becomes a new interactive session). A chat tab's conversation continues only if that session's record still exists (a session where nothing was sent opens as a new session; if the record has been deleted, a note says the start failed, so start a new session with Start). Tabs for targets removed from the configuration are not opened. Changes in the last second or so before quitting (a draft being typed, etc.) may be lost.

Set `restoreTabs: false` to disable it (it always opens `startupTab`, and does not write `tabs.json` either). When the configuration file cannot be read, there is no way to tell whether a target was removed, so the saved tabs are opened as they are. Remote tabs fail to start (a chat tab shows a note, a terminal tab closes), but while the saved tabs include remote ones, `tabs.json` is not written, so fixing the configuration and relaunching brings the original tabs back.

When `tabSummary` is enabled, an LLM gives each tab a name (up to 10 full-width / 20 half-width characters, not overlapping the names of the other open tabs) and a one- or two-sentence summary from the tab's contents. The summary is shown in the tooltip when hovering over the tab, or in a strip below the tab bar (up to 3 lines; anything that does not fit is cut with an ellipsis) (see "Tab names and summaries").

### Chat tab

Starts Claude Code (the `claude` command in stream-json mode) or Codex (`codex app-server`) and shows replies, thinking and tool runs block by block.

- Set the working directory in the `cwd` field at the top and the model with the select (Claude only; Codex follows the settings in `~/.codex/config.toml`), and start the session again with Start / Restart. For Claude, choosing a different model while it is running switches it on the spot
- Typing `/` at the start of a line in the input box shows slash command candidates (including skills) (Claude). `/model sonnet`, `/compact`, `/context`, `/usage`, `/clear` and so on are handled by Claude Code if sent as is. `/resume` is handled by the chat tab and shows the list of past sessions (works with Codex too)
- Of the commands that exist only in Claude Code's interactive screen, the chat tab performs the following itself (Claude). They can be sent even in the middle of a reply
  - `/remote-control [name]` (`/rc`): starts Remote Control and shows a URL for continuing this session on claude.ai. While connected, `RC` appears at the top; clicking it opens that URL. `/rc off` disconnects
  - `/sandbox`: shows the sandbox settings (whether it is enabled, places that cannot be read or written, domains it can reach). Locally, `/sandbox on` / `/sandbox off` switch it and restart as a continuation of the same session (same as `Sandbox` at the top; it does not switch in the middle of a reply)
  - `/status`: version, session, account, model, MCP servers
  - `/permissions`: the list of permission rules (display only; change them in the settings file)
  - `/plan`: switches to plan mode (`Plan` appears at the top). `/plan off` goes back to the previous mode
- Write in the input box at the bottom and send with ⌘Enter (or Send)
- Right after opening, the list of past sessions for that working directory is shown. Choosing one shows the conversation so far, from the first line of its last message, and continues from there (sessions created with `claude` / `codex` in a terminal can be chosen too). Sending a message without choosing starts a new session, and the list goes away
- Tab names and summaries given in chat tabs while `tabSummary` is enabled are remembered per session; the list shows the tab name instead of the title, with the summary below it (see "Tab names and summaries")
- Typing in the input field at the top of the list filters by title (including remembered tab names and summaries) or session ID (from the start; pasting a whole UUID also works). Words separated by spaces leave only the entries containing all of them. Choose with ↑ / ↓ and continue with Enter. The list shows the newest 200 (100 for Codex). When the list was opened by sending `/resume` from the input box, focus moves to the filter field so you can filter right away
- Your messages and the agent's replies are rendered as Markdown (headings, lists, code blocks, tables, etc.). Clicking an `http(s)` link opens it in the browser, and a `mailto` link in the mail app (other links are not opened). Images are not loaded; they are shown as links
- When running a tool needs permission, Allow / Deny buttons are shown
  - When Claude Code suggests a rule for it, there is also `Allow, and don't ask again: …`. The button shows the whole rule, and pressing it saves the rule in the repository's `.claude/settings.local.json`, so the same kind of request is not asked about again. To take a rule back, delete it from that file. It is not shown when your administrator manages the rules. Claude only
- File edits (Claude's Edit / Write and Codex's file changes) are shown as a diff with the number of added and removed lines, both in the tool's block and in the permission prompt. The `JSON` button shows the input as it was sent. The diff is made from the input alone, so for Write, which replaces the whole file, every line appears as added
- When Claude asks with choices (AskUserQuestion), the question and choices are shown. Press a choice or write in the free-text field and press Submit to send the answer. For a single-choice question, if you press a choice after writing in the free-text field, the written text stays, shown faded, and the choice is what is sent. Pressing the free-text field brings that text back as the answer. Decline refuses without answering
- Pasting an image into the input box, or dropping an image file (png / jpg / jpeg / gif / webp) on the window, puts the image in a temporary folder and inserts `[@/that path]` at the cursor in the input box (dropping a non-image file inserts its path). The agent reads that path to see the image. On a remote target the other side cannot read local files, so the image is not attached (a dropped path is inserted as is). Images in the temporary folder are not deleted automatically
- ⌘F searches within the conversation. Enter / ⇧Enter (or ⌘G / ⌘⇧G) move to the next / previous match, and Esc closes. The inputs and outputs of collapsed tools are not searched
- During a reply the Send button turns into Stop; press it or Esc to stop the reply (Esc while the search bar is open closes the search). Running commands stop too (except Codex on a remote target), and you can keep sending messages as is
- Even during a reply, writing in the input box and pressing ⌘Enter (or Queue) puts the instruction in a queue, and the queued instructions are sent one at a time, oldest first, each time the agent becomes idle. The queue appears above the input box and can be edited until sent. `↑+` joins an item to the one above it (merging them into one instruction), and ✕ removes it. What was queued when you pressed Stop or Restart is not sent by itself (it shows `held` and the reason); press Resume to send it in order. If you send a new message instead, that message and the ones you send after it go first, and what was held follows them. What is queued later is sent as soon as the agent is idle. While the queue is waiting for something else, such as your answer to a permission request, it says so
- The row below the header shows short bars for the usage limits of your plan (`5h`, `7d`) and for how full the context is (`Ctx`), as far as the agent reports them. They turn from green to yellow, red and purple; `7d` also looks at how much you would have used by the reset at the current pace. Hover over a bar for the exact values and the reset time
- For local Claude, Claude Code's sandbox state (`Sandbox` / `No Sandbox`) appears at the top. Clicking `Sandbox` disables the sandbox for that working directory and restarts as a continuation of the same session. What it rewrites is `sandbox.enabled` in `.claude/settings.local.json` at the root of the Git repository (outside a repository, the working directory) (the same place as Claude Code's `/sandbox`). The sandbox of other sessions in the same repository is disabled too. This file is created if it does not exist, so keep it out of Git. `/sandbox on` enables it again
- Local Claude can use Claude in Chrome (the Chrome extension) (it is started with `--chrome`). On remote targets it is not available, because the other side cannot connect to your local Chrome
- A Claude session can be moved with Move… to another target (or another directory on the same target) and continued there (see below)
- The buttons above the tab open a terminal and other panes beside the chat (see "Tool panes")
- Closing the tab ends the session (except persistent sessions; see below)

On remote targets, the `claude` / `codex` command must be installed on the server and logged in. Connecting to a macOS target over ssh can end up `Not logged in`, because the credentials (Keychain) cannot be read.

Locally, the `claude` / `codex` command must be found on the PATH of the login shell (`$SHELL`) (PATH set in interactive-shell settings such as `.zshrc` is used too).

The local `$SHELL` and the login shell of remote targets are assumed to be sh-compatible (zsh / bash, etc.). With fish or tcsh, chat tabs and remote terminal tabs cannot start (local terminal tabs work).

#### Moving a session to another target (Claude)

For example, to continue on a server at night a conversation you had been having on a laptop. The reverse direction (server → local) works the same way.

1. On the source, commit and push your work in progress (Beckwell does not move source code)
2. On the destination, clone the same repository and pull the same branch
3. Press Move… at the top of the chat tab, choose the destination target and the cloned directory (if empty, the target's `workingDirectory`), and press Move

The session record Claude Code left (`~/.claude/projects/<directory>/<session ID>.jsonl`) is copied to the same place on the destination, and the tab is replaced with a tab that continues on the destination. The record on the source is not deleted. If the destination already has a record of the same session (when you went there and came back), it is kept as `.jsonl.bak` before being overwritten.

After the move, the conversation shows the result of comparing the git state on both sides. Uncommitted changes, unpushed commits and a different HEAD are reported in red, so bring them in line before continuing. The input box gets a draft saying "this was moved from another place, so the paths in the conversation so far are from the old place"; sending it as is makes the agent less likely to get confused. The text you were writing before the move, and the queued instructions not sent yet, go below it.

Only the conversation record is moved. The contents of the session directory (`<session ID>/`), such as subagent records, are not moved.

#### Persistent sessions (Claude on an SSH target)

Choosing Persistent for Session on the new tab screen starts claude on the target detached from the ssh session. claude keeps running on the target even if the connection drops, the tab is closed or the app quits.

- When the connection drops, the tab shows Reconnect. Pressing it replays the output so far to rebuild the screen, and you can continue. Permission requests and questions that arrived while disconnected can be answered after reconnecting (claude waits until then)
- When you open a Persistent tab on the same target, the screen before the conversation starts lists the other persistent sessions running there. Choosing one connects to that session (the continuation of a closed tab, or a session started from another Mac). ✕ ends it
- When another tab later connects to the same session, the tab that was connected first is disconnected
- A message whose connection dropped while it was being sent does not reach claude (send it again after reconnecting)
- A session is ended by End, ✕ in the list, or Restart while connected. When you choose another session from the list, or a past conversation with /resume, the current session is left on the target if it has been used (you can reconnect from the list), and ended if nobody has used it. Closing a tab ends only a session newly started in that tab that nobody has sent anything to yet. If the session could not be ended, a new one is not started and that session is kept. While there is a persistent session, pressing Enter in the cwd field does not restart
- claude's output and what was sent are kept on the target in `~/.beckwell/sessions/<ID>/` (deleted when the session is ended). The longer the session, the larger it gets, and the longer the replay takes when reconnecting
- The target needs an sh-compatible login shell and `mkfifo` / `tail` / `awk`. On Linux where `systemd-logind` has `KillUserProcesses=yes`, logging out stops claude too

### Project tab

A project tab is for asking without first choosing a repository or folder. On the new tab screen, choose `local` or an SSH target, Chat, and Claude or Codex. **Project** in the Session row is chosen from the start; choose **Simple-agent** for a chat in the working directory.

- The agent runs in the projects folder (`~/beckwell-projects`, or `projects.dir`). For work worth keeping, it creates `<YYYYMMDD>-<topic>/` there and keeps a summary of the conversation in `PROJECT.md`. Small questions are just answered
- `beckwell.json` in the same folder is written by the app: the machine, the start date, the status and the sessions the work was done in
- Ask "have we done this before?" and the agent searches the records of past projects
- For a large part of the work, or one that belongs in a repository, the agent starts sub-agents (Claude, Codex or OpenCode, on the same target). Each one is an ordinary chat tab in the right folder: watch it, answer its permission requests, or write to it. The **Sub-agents** pane lists them, and while it is closed, the bar at the top of the project tab
- In the tab bar, each sub-agent is a small dot after the name of its project tab, in the order they were started. The dot pulses yellow while the sub-agent works, blinks red while it waits for your answer, is green when it is idle (light blue while it has background tasks running) and gray when it is not running. Hover over a dot for its name, click it to open the sub-agent (⌘W then closes it), double-click it to rename it. Dragging the project tab moves the dots along, and they can be reordered within it. While the window is split into panes, a sub-agent that has no room next to its project tab is an ordinary tab marked with `↳`. When the project tab is closed, they become ordinary tabs
- When a sub-agent ends its turn, its answer is saved in `subagents/` in the project folder and sent to the project tab. This also happens after you have stopped the project tab: it answers the report, and only what was queued before Stop stays held
- With `projects.indexDir` set to a folder your machines share (for example `~/Library/Mobile Documents/com~apple~CloudDocs/beckwell-index` in iCloud Drive), the summary of each project is also copied to `<indexDir>/<machine>/<project>.md`. An agent on another machine then answers "we are already doing this, on that machine, in that session". It is off by default, because the summaries leave the machine. Only summaries are shared, not the files or the conversation, and each machine writes only its own folder, so the machines need different names
- The first time a session uses a folder for a project's sub-agent, a card shows the agent, the folder and the whole prompt, and nothing starts until you press **Allow**. The folder is then remembered for that session and project, also when the session is resumed. On a target with `skipPermissions`, the card warns that the sub-agent will not ask about anything after that. Another session that takes up the project is asked again (a read-only permission does not cover changing files). Folders inside it are asked about separately. `projects.confirmSubagents` can also be `always` or `never`. The answers are kept in `project-approvals.json` next to the configuration file; delete it to be asked again
- Up to 4 sub-agents work at a time (`projects.maxSubagents`), and two of them cannot change files in the same git working tree at once. Sub-agents use your own permission settings. A read-only one cannot write at all in Codex, and runs without MCP servers; in Claude the edit tools are off, but a shell command can still write if your rules allow it, so it is asked about as one that can change files; OpenCode cannot be started read-only
- Quitting Beckwell cuts off the sub-agents that are working. On the next launch their tabs reopen, and the project tab shows a held message about each
- A new project tab lists your projects to go on with: every one that has a `beckwell.json`, whichever agent worked on it, and the sessions of this tab's agent that belong to no project. `Claude` / `Codex` marks tell who worked on each. Choosing a session of the other agent opens it with that agent in the same tab
- The **Files** pane shows the files of the project. Click a file for a preview of Markdown, PDF, images, CSV / TSV, `.xlsx` (the values of the first 1000 rows and 100 columns) and text: in the **Preview** pane when the window is at least 1200px wide, otherwise in a window of its own. Web pages are shown as text. Other files, such as `.xls` and `.docx`, open in the default app
- Right-click a file for **Open in Pane**, **Open in New Window**, **Reveal in Finder**, **Copy Full Path**, **Insert Path into Chat** (`[@/full/path]`) and **Type Path into Terminal** (typed, not run)
- **Edit** in the preview of a Markdown file opens an editor (⌘S saves), and **Preview** shows the result. If the file was changed on the disk meanwhile, by the agent for example, it is not overwritten: you are told, and keep your edits until you discard them. Closing the tab or the window, or choosing another file, asks about unsaved edits; quitting with ⌘Q does not
- If you edit `PROJECT.md` yourself, the agent has to carry your edits over before it can replace the file
- `AGENTS.md` and `CLAUDE.md` in the projects folder explain the layout to agents opened there outside Beckwell. They are created once and never overwritten
- **On an SSH target**, the agent, its sub-agents and the records are all on the target. The folder and the limits come from the `projects` section of `~/.config/beckwell/config.yaml` on the target, if it has one (its `config_override_command` is not run); otherwise the defaults are used. Only `confirmSubagents` is taken from this machine, and the allowed folders are kept here, because agents on the target could change the settings there. The target needs only a plain `sh`. **Files** previews files up to 20 MB from there
- **When the SSH target is a Mac**: for an `indexDir` in iCloud Drive, or work in Documents or Desktop, turn on "Allow full disk access for remote users" in System Settings > General > Sharing > Remote Login on that Mac; otherwise macOS refuses access over SSH, and Beckwell says that the index cannot be read or written. Claude may also say `Not logged in` there, because its login is in the Keychain, which SSH sessions cannot read until it is unlocked (`security unlock-keychain`)
- If a report cannot be saved because the connection is lost, Beckwell keeps it and tries again every minute, also after a restart. A change that could not be saved is always told to the agent as an error
- A project tab cannot be **Persistent** as well (while disconnected, nobody would answer the agent's tool calls), and is not available on Kubernetes (the records would be lost with the pod). OpenCode can only be a sub-agent
- The `beckwell` command opens a project tab too, unless it is given a `DIRECTORY` or `--resume`
- A session that was not started in a project tab does not get the tools in Codex when it is continued in one

### Terminal tab

1. The terminal is shown at the top and the input area at the bottom
2. Type text in the input area and send it with Command + Enter (macOS) or Ctrl + Enter (Windows/Linux)
3. The text is sent to the terminal and the input area is cleared
4. Cmd + click opens a URL in the terminal in the browser

Choosing Claude / Codex as the Agent runs that command (on remote targets, you are back in the shell when it exits). Choosing Shell leaves a plain shell, and locally runs `startupCommand`. On remote targets it always opens in the target's `workingDirectory`.

Exiting the shell (`exit`) closes the tab.

### Terminal pane

Another terminal beside a chat tab or a terminal tab. Show it with ⌘D or the terminal button above the tab; in a chat tab that shows only the chat, it also opens by itself when the window gets wider than 1200px.

- It is a shell on the same target and working directory as the tab (`startupCommand` is not run). In a local terminal tab, it opens in the directory that shell is currently in
- ⌘D or the button hides the pane and keeps the shell running. ✕ in the pane ends the shell
- Pressing ⌘F in the terminal pane searches it, including the scrollback. Enter / ⇧Enter (or ⌘G / ⌘⇧G) move to the next / previous match, and Esc closes. If one line is selected in the terminal when you open the search bar, that becomes the search term

### Command line

Beckwell → Install beckwell CLI in the menu creates a symlink to the app's executable at `/usr/local/bin/beckwell` (asks for an administrator password if it cannot write there). If you move the `.app`, install it again.

```bash
beckwell .                                 # Open a new tab in the current directory
beckwell ~/workspace/my-project            # Open in the given directory
beckwell                                   # Just bring the window to the front
beckwell -p "Review this PR"                # Open a new tab with the message in the input box
git diff | beckwell                        # Use standard input as the message
beckwell --submit -p "Update the dependencies" ~/workspace/my-project  # Send it too
beckwell --submit ~/workspace/my-project < prompt.md                  # Send the contents of standard input
beckwell -t --title "Daily report" --summary "Write the daily report" ~/workspace/my-project  # Set the tab's name and summary
beckwell -t --target amedeo --agent codex  # Open a new tab with an empty input box
beckwell --target amedeo --resume <SESSION_ID> /home/me/my-project    # Continue a session on a target
beckwell -p "ls -la" --mode terminal --agent shell
```

| Option | Description |
|---|---|
| `-p`, `--preset-message <TEXT>` | Open a new tab and put TEXT in the input box (not sent unless `--submit` is given) |
| `-s`, `--submit` | Send the message (`-p` or standard input) as soon as the agent is ready. Chat screen only |
| `-t`, `--new-tab` | Open a new tab with an empty input box |
| `--target <NAME>` | Target (default `local`) |
| `--mode <chat\|terminal>` | Screen (default `chat`) |
| `--agent <claude\|codex\|opencode\|shell>` | What to start (default `claude`) |
| `--resume <SESSION_ID>` | Continue a past session of Claude Code or Codex. Chat screen only. `DIRECTORY` must be the directory the session was started in |
| `--from-top` | With `--resume`: load the whole conversation and show it from the beginning, not from the last message. Not with `--submit` |
| `--ask-permissions` | Ask before the agent changes anything, even on a target with `skipPermissions: true`. For chat tabs of Claude and Codex. The tab keeps it over Restart, Move… and reopening |
| `--title <TEXT>` | The tab's name. Treated the same as a name given by double-clicking the tab, and not replaced by the automatic name |
| `--summary <TEXT>` | The tab's summary. Not replaced by the automatic summary (`tabSummary`), and stays until the tab is closed |
| `--notify` | Show an OS notification when opening the tab. The title is `--title`, the body `--summary` |
| `--license` | Prints Beckwell's license and the third-party notices to stdout and exits (does not start or contact the app). The Windows release build is a GUI-subsystem program and shows nothing in a console, so redirect it there: `beckwell.exe --license > licenses.txt` |

- Giving `DIRECTORY` opens a new tab with that directory as cwd (`-t` is not needed). Local relative paths are resolved from the directory where the CLI was run, so `beckwell .` is the same as `beckwell "${PWD}"`. Without `-t`, it can be combined with a message from standard input (`git diff | beckwell .`). Works for both local chats and terminals. For a remote target, `DIRECTORY` is an absolute path on the target (it is not looked up on this machine); without it, a terminal or OpenCode tab uses the target's `workingDirectory`, and a new Claude or Codex chat is a project tab
- When neither `-p` nor `-t` is given and standard input is a pipe or a file, its contents become the message. Input from a terminal is not read
- `--target` / `--mode` / `--agent` / `--ask-permissions` / `--title` / `--summary` / `--notify` are used only when opening a new tab (if none of `-p` / `-t` / `--resume` / `DIRECTORY` / standard input is given, they are ignored with a warning)
- `--title` and `--summary` are joined into one line (newlines become spaces), and the name is cut at 100 characters and the summary at 500. A value of only whitespace is treated as not given. They can be set on both chat and terminal tabs
- A given name can be changed or removed by double-clicking the tab. There is no way to change or remove a given summary from the screen. The summary appears in the summary bar (when `tabSummary` is enabled with `display: bar`) or in the tooltip when hovering over the tab. For chat tabs, the name and summary also appear in the list of past sessions
- If the target is not in `targets`, or the agent given cannot be used on that target, it shows an error and exits
- If the app is not running, it opens the given tab instead of the startup tab
- The message, name and summary together can be up to about 1MB

- The `--notify` notification appears even when Beckwell is in front. Without `--title` the title is `Beckwell`, and without `--summary` the body is the agent, target and directory. The message contents are not shown in the notification. On macOS, the OS asks for notification permission the first time. Until it is allowed, no notification appears, and the command's exit code does not show this either (change it in System Settings → Notifications → Beckwell; banners do not appear during a Focus mode either)

#### Starting work from cron

With `--submit`, it opens the tab and sends the first message automatically. A tab that receives a permission request or a question gets a `!`, so answer it on screen.

```
0 9 * * 1-5 /usr/local/bin/beckwell --submit --notify --agent claude --title "Daily report" /Users/me/workspace/my-project < /Users/me/prompts/daily.md
```

- With `--title` / `--summary`, the name and summary in the tab bar tell you what the tab was opened for
- With `--notify`, an OS notification tells you that Beckwell received the request; it does not tell you whether the agent could start. The end of the work and permission requests are notified separately, without this option, while you are not looking at the tab (see "Notifications"). Banners disappear after a few seconds, so if you are often away from the desk, change Beckwell's notifications in System Settings to a style that stays until dismissed
- After updating the app, relaunch it. If the old version is still running, requests with new options are discarded while the exit code is still 0
- cron's PATH does not include `/usr/local/bin`, so write the full path. `%` in a crontab is treated as a newline, so pass long prompts from a file
- It puts the app on screen, so you need to be logged in to the Mac. Each run opens a new tab and brings the window to the front
- When the message is empty, it exits with exit code 2 without opening a tab. Success (exit code 0) only means it was handed to the app; it says nothing about the result of the agent's work
- When the agent could not be started, the message stays in the queue above the input box. Press Resume after Start to send it

#### Skill for agents

A skill that teaches AI agents how to use this command line (`skills/beckwell/SKILL.md`) is included. Agents use it to hand work off to another tab, or to open a tab to show the user.

```bash
npx skills add ytyng/beckwell --skill beckwell      # into ./<agent>/skills (this project)
npx skills add ytyng/beckwell --skill beckwell -g   # into ~/<agent>/skills (all projects)
```

### Quitting (macOS)

Command+Q asks before quitting ("Quit Beckwell?" as a sheet on the window), because every tab closes with the app
(chat agents and terminal sessions stop; persistent SSH sessions keep running on the server). Press Quit (the
default button, so Return works too) or Command+Q again to quit. Choosing Quit Beckwell in the app menu
with the mouse, the Dock's Quit, logging out and shutting down quit without asking.

### Updating

Beckwell → Check for Updates… looks for a newer Release. If there is one, it asks before downloading anything: Install and Restart stops every agent and shell running in the tabs (the question counts them; a reply or a command in progress is cut off, persistent SSH sessions keep running on the server), installs the new version and starts it again, and the tabs reopen as after any quit. Versions before 0.65.0 do not have the menu item; update them once by hand (the `.dmg` / installer from the Release, or `brew upgrade --cask beckwell`).

### When it crashes

Why it crashed is recorded in `~/Library/Logs/Beckwell/` on macOS and `%LOCALAPPDATA%\beckwell\logs\` on Windows. When reporting a bug, please send these along with the crash report.

- `panic.log`: the message and backtrace of a Rust panic
- `exceptions.log` (macOS only): Objective-C exceptions thrown by AppKit while handling events. The app keeps running without crashing, but a record is kept

## Configuration

You can put a configuration file at:

```
${HOME}/.config/beckwell/config.yaml
```

### Settings screen

**Settings…** (Cmd+,) in the app menu edits this file with a form. It covers adding and editing targets (`targets`), the startup tab, the position of the tab bar (`tabPosition`), the tool panes (`toolPanes`) and split panes (`panes`) (all applied as soon as they are saved), tab names and summaries (`tabSummary`), and `config_override_command`.

- The API key (`tabSummary.apiKey`) is not shown on screen. Choosing "Get it from 1Password (recommended) — see below" lets you copy an example of the YAML to store in 1Password and the `op read "op://<vault>/<item>/<field>"` to write in `config_override_command`. "Enter it here (stored as plain text in config.yaml)" writes it to config.yaml in plain text
- Values provided by `config_override_command` show "Overridden by 1Password", cannot be edited, and are never written back to config.yaml. **Test** runs the command and shows only the number of values it overrides
- Saving rewrites the file, so comments are lost (if there are comments, it asks once before saving, and keeps the file from before the first overwrite as `config.yaml.bak`). To keep comments, open the file in an editor with **Open config file**
- The whole configuration is validated before saving, and it is not saved if there is a mistake such as a mistyped target

### Keeping secrets out of config.yaml (config_override_command)

```yaml
config_override_command: op read "op://development/beckwell/config-yaml"
```

The command's standard output (YAML) is layered over config.yaml (the fetched side wins; mappings are merged all the way in, anything else is replaced as a whole). It does not go through a shell, so pipes, redirects and variable expansion cannot be used. It times out after 60 seconds. The result is remembered until config.yaml changes, so 1Password authentication happens only the first time. When fetching fails, it runs with config.yaml alone.

### Example configuration

```yaml
# Command run automatically when a local shell terminal tab is opened
startupCommand: echo "Hello, Beckwell!"

# Directory where local chat tabs start claude
workingDirectory: ~/workspace/my-project

# Reopen the tabs that were open at quit on the next launch (default true)
restoreTabs: true

# Tab opened at startup (default: a local Claude project tab; only when there are no tabs to reopen)
startupTab:
  target: local    # default local
  mode: chat       # chat / terminal
  agent: claude    # claude / codex / shell (shell is terminal only)
  project: true    # Optional. A project tab, where there is one (default true); false for an ordinary chat

# Targets other than local
targets:
  # An SSH server
  - name: my-server
    ssh: user@my-server.example.com   # Destination passed to ssh (a Host in ~/.ssh/config works too)
    workingDirectory: ~/workspace     # Optional
    skipPermissions: true             # Optional. Start without permission prompts
    forwardAgent: true                # Optional. ssh agent forwarding (disabled by default)
    avatar: ~/Pictures/my-server.png  # Optional. Icon shown in the tab and at the top of the conversation (an http(s) URL works too)
    opBridge:                         # Optional. op-bridge reverse tunnel (read the Mac's 1Password from the target)
      remoteHome: /home/user          # Home directory on the target (absolute path)
      host: my-server                 # Optional. Socket name on the Mac side. Defaults to name

  # A Kubernetes deployment (kubectl picks the pod)
  - name: my-pod
    kubernetes:
      kubeconfig: ~/.kube/config-my-cluster   # Optional
      context: my-context                     # Optional
      namespace: my-namespace                 # Optional
      deployment: my-deployment
      container: main                         # Optional
    workingDirectory: /workspace              # Optional
    agents: [claude]                          # Optional. Only claude on a target without codex

# Automatic tab names and summaries (disabled by default)
tabSummary:
  enabled: true
  provider: claude-code   # claude-code / codex / fm / openai / anthropic
  display: tooltip        # tooltip (when hovering over the tab) / bar (strip below the tab bar, up to 3 lines)
  model: ""               # Empty means the per-provider default
  command: ""             # Command started for claude-code / codex / fm. Empty means claude / codex / fm
  apiKey: ""              # API key for openai / anthropic. Empty means OPENAI_API_KEY / ANTHROPIC_API_KEY
  intervalSeconds: 120    # Minimum interval between regenerations for the same tab (15 seconds or more)
```

### Available settings

- `startupCommand`: a command run automatically in the shell when a local shell terminal tab is opened (optional)
- `workingDirectory`: the working directory used when a local chat tab's `cwd` field is empty (optional). If not given, the home directory
- `agentCommands`: the command started for each agent on local, in place of `claude` / `codex` / `opencode` (optional). For example, `opencode: opencode-min` starts your own `opencode-min`. Used by chat and terminal tabs. Write a command name in PATH or an absolute path; `~`, spaces and arguments are not accepted, so use a wrapper script to add arguments. The arguments Beckwell adds (such as `acp` for OpenCode in Chat) are passed to it, and it must hand them on to the agent. When it cannot be read or is wrong, agents do not start on local (Shell does). Write it in config.yaml rather than in what `config_override_command` prints: when that command fails, its values are not used and the ordinary command starts. Tab names and summaries have their own `tabSummary.command`. Only in the file, not on the Settings screen
- `restoreTabs`: reopen the tabs that were open at quit on the next launch (optional; default `true`). The state is kept in `tabs.json` (the same directory as the configuration file). With `false`, it is not even written. See "Tab restore"
- `startupTab`: the tab opened at startup (optional). Opened when there are no tabs to reopen (first launch, quitting after closing all tabs, `restoreTabs: false`). A target that is not in `targets` opens as `local`. It is a project tab (see "Project tab") unless `project: false`; where there is none (Terminal, OpenCode, Kubernetes), an ordinary tab opens. Versions before 0.73.0 refuse the configuration file when it has `project`
- `targets`: the list of targets other than local (optional)
  - `name`: the name shown on the new tab screen. `local` cannot be used
  - Write exactly one of `ssh` or `kubernetes`
  - `workingDirectory`: the working directory on that target (optional). If not given, the directory you land in when connecting
  - `agents`: the agents available on that target (optional). List the ones available among `claude` / `codex` / `opencode`. If not given, all. Those not listed cannot be chosen on the new tab screen (Terminal's Shell can be chosen regardless of this setting)
  - `agentCommands`: the same as `agentCommands` above, for that target (optional). The one at the top level is not used on targets
  - `skipPermissions`: with `true`, agents run on that target without permission prompts (optional; default `false`). Claude starts with `--dangerously-skip-permissions`, and Codex with no approvals and no sandbox (Terminal uses `--dangerously-bypass-approvals-and-sandbox`, Chat uses `approval_policy=never` and `sandbox_mode=danger-full-access`). On the new tab screen, the Agent buttons get a `Yolo` mark. For Claude in Chat, questions to the user (AskUserQuestion) still appear on screen. Claude Code refuses `--dangerously-skip-permissions` as root, so in a container that runs as root, set the environment variable `IS_SANDBOX=1`
  - `forwardAgent`: with `true`, ssh does agent forwarding (`-A`) (optional; `ssh` targets only). Default `false`, which passes `-a` to disable it (`ForwardAgent yes` in `~/.ssh/config` has no effect either)
  - `opBridge`: sets up an [op-bridge](https://github.com/ytyng/1password-bridge) reverse tunnel (optional; `ssh` targets only). Adds `-o ControlPath=none -R <remoteHome>/.op-bridge/beckwell-<unique name>.sock:~/.op-bridge/<host>.sock` to the ssh of terminal tabs and of chat tab agents, so that `op read` / `op run` on the target can ask the Mac's 1Password for reads. Not added when `op-bridge daemon` is not running on the Mac (no `~/.op-bridge/<host>.sock`). `remoteHome` is the absolute path of the home directory on the target (`:`, `\` and spaces cannot be used), and `host` is the socket name on the Mac side and the name shown in the approval dialog (defaults to `name`). On the target, run `op-bridge setup-remote` first to create `~/.op-bridge`
  - `avatar`: the target's avatar (optional). An `http://` / `https://` URL, or the path of a local image file (an absolute path or `~/`; png / jpg / gif / webp, up to 2MB). When given, the tab shows the avatar instead of the target's name (the name appears on hover), and chat tabs also show it at the top of the conversation. If it cannot be loaded, the name is shown instead. A URL image is loaded from that URL each time a tab is opened

- `tabSummary`: automatic tab names and summaries (optional; disabled by default). See "Tab names and summaries" below
- `notifications`: OS notifications of chat tabs you are not looking at (optional). See "Notifications"
  - `waiting`: a permission request or a question is waiting for your answer (default `true`)
  - `finished`: the reply ended (default `true`)
- `tabPosition`: where the tab bar is: `top` (default), `left` or `responsive` (optional). See "Tabs"
- `projects`: project tabs (optional). See "Project tab"
  - `dir`: the folder for the records (default `~/beckwell-projects`). An absolute path or one starting with `~/`. Existing records are not moved when it is changed
  - `maxSubagents`: how many sub-agents may work at the same time (default 4, 1 to 16)
  - `confirmSubagents`: when to ask before a sub-agent starts: `new-folder` (default), `always` or `never`
  - `indexDir`: a folder shared between machines, to which the summaries are copied (default: none). The folder above it must exist
- `toolPanes`: the window widths the tool panes go by (optional). 0: never. See "Tool panes"
  - `terminalMinWidth` (default 1200): when the window gets wider than this, the terminal opens in the chat tabs that show only the chat
  - `previewMinWidth` (default 1200): from this width a clicked file opens in the preview pane. In a narrower window it opens in a window of its own, unless the preview pane is open
  - `filesMinWidth` and `listsMinWidth` of versions up to 0.79.0 are ignored
- `panes`: split panes (optional). See "Split panes"
  - `columnBreakpoints`: add a column each time the width goes past one of these (default `[]`). Up to 3 ascending whole numbers greater than 0. `[]` never splits side by side
  - `rowBreakpoints`: add a row each time the height goes past one of these (default `[]`). The same rules as `columnBreakpoints`

### Tab names and summaries

With `tabSummary.enabled: true`, the recent part of a tab whose contents changed is passed to an LLM, which gives the tab a name and a summary. This feature sends screen contents out, so it is disabled by default.

| `provider` | What it uses | Default model |
|---|---|---|
| `claude-code` | The Claude Code CLI (`claude -p`). Runs on your Claude subscription | `haiku` |
| `codex` | The Codex CLI (`codex exec`). Runs on your ChatGPT subscription | The CLI's default |
| `fm` | `fm respond` (macOS on-device Foundation Models). Nothing leaves the Mac | — |
| `openai` | The OpenAI API (`apiKey` or the environment variable `OPENAI_API_KEY`) | `gpt-6-luna` |
| `anthropic` | The Anthropic API (`apiKey` or the environment variable `ANTHROPIC_API_KEY`) | `claude-haiku-5-5` |

- **What is sent**: for terminal tabs, the last 120 lines of the screen (the normal buffer); for chat tabs, the last 8,000 characters of the conversation (the text of the user and the agent, and the names of the tools used) (2,000 characters for `fm`); plus the names of the other tabs. The display of full-screen apps such as vim, and thinking, are not sent
- **When it is sent**: when there has been no activity for 5 seconds after the contents changed. At most once per `intervalSeconds` (default 120 seconds) for the same tab, and one at a time overall. The same contents as last time are not sent
- **The CLI is started unable to use tools**: tab contents can contain text that looks like instructions, so `claude` is started with `--tools ""` and without reading MCP or settings files, and `codex` with command execution, image loading, the browser, app integrations and subagents turned off and without reading `~/.codex/config.toml`, in an empty temporary directory. The CLI always runs locally, started through an interactive login shell like the chat tab agents (even for tabs on remote targets, the summary is made by the local CLI)
- **Claude Code / Codex for summaries require the sandbox**: for Claude Code, besides enabling it, continuing when it is unavailable and re-running outside the sandbox are forbidden. For Codex, `read-only` and `approval_policy=never` are given. If Claude Code has administrator-distributed settings (managed settings), those take precedence over the launch arguments.
- When it fails (no CLI, not logged in, no API key, etc.), the name stays as it is and the reason appears where the summary goes
- In a tab with a name given by the user (double-clicking the tab, `--title` on the command line) or a summary given with `--summary` on the command line, those are shown. Sending to the LLM continues (the automatic name and summary keep updating behind the scenes, and removing the name brings back the automatic one). In a tab with a given summary, the failure reason is not shown
- The settings are read when the app starts (enabled / disabled and where to show it). `provider` and the like are read again for each generation
- Chat tab names and summaries are kept per session ID in `session-summaries.json` in the same directory as the configuration file (readable only by you; the newest 1000), and appear in the list of past sessions. A continued conversation is summarized again from the conversation laid out when it is opened. `claude` / `codex` sessions in terminal tabs do not get one. Conversation continued in a terminal after the summary was made is not included in the summary
- Where it is shown can be switched, only while the app is running, with Show summary bar in the `⋮` menu at the right end of the chat tab header (config.yaml is not rewritten). While the bar is hidden, the summary appears in the tooltip when hovering over the tab

When the configuration file has an error, the new tab screen shows the reason and the only target is `local`. The configuration file is read again each time the new tab screen opens.

SSH targets must be reachable without being asked for a password (key authentication or ssh-agent).

## License

MIT License. See [LICENSE](LICENSE).

The bundled font (`static/fonts/RobotoMonoNerdFontMono-*.ttf`, RobotoMono from [Nerd Fonts](https://github.com/ryanoasis/nerd-fonts)) is under the Apache License 2.0. See [static/fonts/LICENSE.txt](static/fonts/LICENSE.txt).

## Third-party licenses

The licenses of the third-party libraries and assets bundled into the app (npm packages in the web view, Rust crates, the WebView2 loader on Windows, what the Windows NSIS installer embeds, and the RobotoMono Nerd Font with its glyph sets) are in [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt). In the app, open **Beckwell → Third-Party Licenses** (directly below About Beckwell; the same menu on Windows); it shows Beckwell's own MIT license first, then the notices. `beckwell --license` prints the same text (on Windows, redirect it to a file: the release build is a GUI-subsystem program, so a console shows nothing).

The file is generated; do not edit it by hand. After adding or upgrading a dependency (npm or Cargo), updating the `vendor/beckwell-ai-chat` submodule, or changing a bundled asset, regenerate it and commit the result:

```bash
pnpm install
pnpm notices   # needs cargo-about (the version pinned in scripts/generate-third-party-notices.sh)
```

The PR CI runs `scripts/generate-third-party-notices.sh --check` and fails if the committed file is out of date.

## Reference projects

- [secondary-terminal](https://github.com/ytyng/secondary-terminal) - a terminal implementation as a VSCode extension
- [textpad](https://github.com/ytyng/textpad) - a text editor app that uses the ACE editor

### Notarizing local builds

`pnpm local-deploy` uses the `cyberneura-notary` profile in the Keychain, and installs only after verifying the Developer ID signature, Hardened Runtime, timestamp, Apple notarization and staple. `NOTARY_PROFILE` selects a different profile. If authentication or notarization fails, the existing `/Applications/Beckwell.app` is not replaced. Running sessions are not ended, so restart the app in use when convenient.

On a Mac where the profile is not registered, run `xcrun notarytool store-credentials cyberneura-notary --team-id 2YN5TLNQ9J` and enter the Apple ID for notarization and the app-specific password interactively. For the credentials, refer to `development/github-secrets-apple-signing/env` in 1Password, and do not write them into source or logs.
