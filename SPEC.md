This project is an app that makes CLI agents such as Claude Code easier to use.

The aim is, in the end, a user experience like Claude Desktop.

Claude Desktop has strict token limits, so the intent is to make chatting possible through Claude Code as well.

At the moment nothing has been written yet; only the initial Tauri setup is done.

# Screen layout

The CLI terminal is shown at the top.
The user's input area is shown in the bottom 60px.

## CLI terminal
Shown at the top of the app UI.
Implement the terminal with xterm.js (WebGL mode).

Implement the shell backend in Rust.

## User input area
Shown at the bottom of the app UI.
The text input area is implemented with ACE.

Command + Enter sends the input to the CLI terminal, and the sent text is cleared.

# Configuration file

${HOME}/.config/beckwell/config.yaml

The configuration file is stored here.

# Reference apps
## secondary-terminal
/Users/ytyng/workspace/secondary-terminal

A VSCode extension. Its basic structure is the same as this app.

Note that secondary-terminal uses Python for the shell backend,
but in this app, implement the shell backend in Rust.


## textpad
/Users/ytyng/workspace/textpad
A text editor app that uses ACE.
Refer to it for how to use ACE and how to load config.yaml.
