<script lang="ts">
  import { onMount } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';

  let terminalElement: HTMLDivElement;
  let editorElement: HTMLDivElement;
  let terminal: any;
  let editor: any;

  onMount(async () => {
    // xterm.js の動的インポート
    const { Terminal } = await import('@xterm/xterm');
    const { WebglAddon } = await import('@xterm/addon-webgl');
    const { Unicode11Addon } = await import('@xterm/addon-unicode11');

    // Terminal の初期化
    terminal = new Terminal({
      cursorBlink: true,
      fontSize: 14,
      fontFamily: 'Menlo, Monaco, "Courier New", monospace',
      theme: {
        background: '#1e1e1e',
        foreground: '#d4d4d4',
      },
      allowProposedApi: true,
    });

    // Unicode11 アドオンを読み込み
    const unicode11Addon = new Unicode11Addon();
    terminal.loadAddon(unicode11Addon);
    terminal.unicode.activeVersion = '11';

    // WebGL アドオンを読み込み (高速レンダリング)
    try {
      const webglAddon = new WebglAddon();
      terminal.loadAddon(webglAddon);
    } catch (e) {
      console.warn('WebGL addon could not be loaded:', e);
    }

    terminal.open(terminalElement);

    // ターミナルの入力を Rust に送信
    terminal.onData((data: string) => {
      invoke('terminal_input', { data });
    });

    // ターミナルのリサイズイベント
    terminal.onResize((size: { cols: number; rows: number }) => {
      invoke('terminal_resize', { cols: size.cols, rows: size.rows });
    });

    // ACE エディタの動的インポート
    const ace = await import('ace-builds');
    await import('ace-builds/src-noconflict/mode-markdown');
    await import('ace-builds/src-noconflict/theme-monokai');
    await import('ace-builds/src-noconflict/ext-language_tools');
    await import('ace-builds/src-noconflict/keybinding-vscode');

    // ACE エディタの初期化
    editor = ace.edit(editorElement);
    editor.setTheme('ace/theme/monokai');
    editor.session.setMode('ace/mode/markdown');
    editor.setKeyboardHandler('ace/keyboard/vscode');
    editor.session.setUseWrapMode(true);
    editor.setOptions({
      fontSize: '14px',
      showPrintMargin: false,
      enableBasicAutocompletion: true,
      enableLiveAutocompletion: false,
    });

    // Command + Enter で送信
    editor.commands.addCommand({
      name: 'sendInput',
      bindKey: { win: 'Ctrl-Enter', mac: 'Command-Enter' },
      exec: () => {
        const text = editor.getValue();
        if (text.trim()) {
          invoke('terminal_input', { data: text + '\n' });
          editor.setValue('');
        }
      },
    });

    // Rust から出力を受け取る
    const { listen } = await import('@tauri-apps/api/event');
    listen('terminal_output', (event: any) => {
      terminal.write(event.payload);
    });

    // シェルを起動
    await invoke('start_shell');

    // ウィンドウリサイズ時にターミナルをフィット
    const fitAddon = terminal._addonManager?._addons?.find(
      (a: any) => a.instance?.fit
    )?.instance;
    if (fitAddon) {
      const resizeObserver = new ResizeObserver(() => {
        fitAddon.fit();
      });
      resizeObserver.observe(terminalElement);
    }
  });
</script>

<svelte:head>
  <link
    rel="stylesheet"
    href="https://cdn.jsdelivr.net/npm/@xterm/xterm@5.5.0/css/xterm.css"
  />
</svelte:head>

<div class="app-container">
  <div class="terminal-container" bind:this={terminalElement}></div>
  <div class="editor-container" bind:this={editorElement}></div>
</div>

<style>
  :global(body) {
    margin: 0;
    padding: 0;
    overflow: hidden;
  }

  .app-container {
    display: flex;
    flex-direction: column;
    height: 100vh;
    width: 100vw;
  }

  .terminal-container {
    flex: 1;
    overflow: hidden;
    background-color: #1e1e1e;
  }

  .editor-container {
    height: 60px;
    border-top: 1px solid #444;
  }
</style>
