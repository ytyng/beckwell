<script lang="ts">
  import { onMount } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';

  let terminalElement: HTMLDivElement;
  let editorElement: HTMLDivElement;
  let terminal: any;
  let editor: any;
  let resizeObserver: ResizeObserver;

  onMount(async () => {
    // xterm.js の動的インポート
    const { Terminal } = await import('@xterm/xterm');
    const { CanvasAddon } = await import('@xterm/addon-canvas');
    const { Unicode11Addon } = await import('@xterm/addon-unicode11');

    // フォントを明示的にロード
    try {
      await document.fonts.ready;
      await document.fonts.load('14px "RobotoMono Nerd Font Mono"');
      console.log('Fonts loaded successfully');

      // 実際に利用可能なフォントを確認
      const availableFonts = [];
      for (const font of document.fonts) {
        if (font.family.toLowerCase().includes('roboto') || font.family.toLowerCase().includes('nerd')) {
          availableFonts.push(font.family);
        }
      }
      console.log('Available Nerd/Roboto fonts:', availableFonts);
    } catch (e) {
      console.warn('Font loading failed:', e);
    }

    // Terminal の初期化
    terminal = new Terminal({
      cursorBlink: true,
      fontSize: 14,
      letterSpacing: 0,
      lineHeight: 1.2,
      fontFamily: '"RobotoMono Nerd Font Mono", "RobotoMono Nerd Font", "Roboto Mono", Consolas, "Courier New", monospace',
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

    // Canvas アドオンを読み込み (NerdFont 対応のため)
    try {
      const canvasAddon = new CanvasAddon();
      terminal.loadAddon(canvasAddon);
      console.log('Canvas addon loaded successfully');
    } catch (e) {
      console.warn('Canvas addon could not be loaded:', e);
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

    // Command + Enter で送信 (ACE コマンド)
    editor.commands.addCommand({
      name: 'sendInput',
      bindKey: { win: 'Ctrl-Enter', mac: 'Command-Enter' },
      exec: () => {
        const text = editor.getValue();
        if (text.trim()) {
          const trimmedContent = text.trimEnd();
          invoke('terminal_input', { data: trimmedContent });
          setTimeout(() => {
            invoke('terminal_input', { data: '\r' });
            editor.setValue('', -1);
          }, 200);
        }
      },
    });

    // DOM イベントリスナーを追加 (Command+Enter の確実な検知のため)
    editorElement.addEventListener('keydown', function(event) {
      if (event.key === 'Enter' && (event.metaKey || event.ctrlKey) && !event.shiftKey && !event.altKey) {
        event.preventDefault();
        event.stopPropagation();

        const content = editor.getValue();
        if (content.trim()) {
          const trimmedContent = content.trimEnd();
          invoke('terminal_input', { data: trimmedContent });

          setTimeout(() => {
            invoke('terminal_input', { data: '\r' });
            editor.setValue('', -1);
          }, 200);
        }
        return false;
      }
    }, true);

    // Rust から出力を受け取る
    const { listen } = await import('@tauri-apps/api/event');
    listen('terminal_output', (event: any) => {
      terminal.write(event.payload);
    });

    // シェルを起動
    await invoke('start_shell');

    // ターミナルのリサイズ処理を設定
    let lastResizeTime = 0;

    const setTerminalSize = () => {
      if (!terminal || !terminalElement) return;

      const terminalRect = terminalElement.getBoundingClientRect();
      const availableWidth = terminalRect.width - 20;
      const availableHeight = terminalRect.height - 5;

      // 文字幅を正確に測定
      const measurer = document.createElement('div');
      measurer.style.position = 'absolute';
      measurer.style.visibility = 'hidden';
      measurer.style.fontFamily = 'RobotoMono Nerd Font Mono, RobotoMono Nerd Font, Roboto Mono, Consolas, Courier New, monospace';
      measurer.style.fontSize = '14px';
      measurer.style.lineHeight = '1.4';
      measurer.style.whiteSpace = 'pre';
      measurer.textContent = 'M'.repeat(10);

      document.body.appendChild(measurer);
      const rawCharWidth = measurer.getBoundingClientRect().width / 10;
      const rawLineHeight = measurer.getBoundingClientRect().height;
      document.body.removeChild(measurer);

      // 調整係数を適用
      const widthAdjustment = 0.88;
      const heightAdjustment = 1.34;

      const adjustedCharWidth = rawCharWidth * widthAdjustment;
      const adjustedLineHeight = rawLineHeight * heightAdjustment;

      const cols = Math.floor(availableWidth / adjustedCharWidth);
      const rows = Math.floor(availableHeight / adjustedLineHeight);

      const finalCols = Math.max(cols, 20);
      const finalRows = Math.max(rows, 5);

      if (terminal.cols !== finalCols || terminal.rows !== finalRows) {
        terminal.resize(finalCols, finalRows);
      }
    };

    // ResizeObserver を設定
    resizeObserver = new ResizeObserver(() => {
      const now = Date.now();
      if (now - lastResizeTime < 100) {
        return;
      }
      lastResizeTime = now;
      setTimeout(setTerminalSize, 30);
    });

    resizeObserver.observe(terminalElement);

    // 初回のリサイズ
    setTimeout(setTerminalSize, 100);
  });
</script>

<svelte:head>
  <link
    rel="stylesheet"
    href="https://cdn.jsdelivr.net/npm/@xterm/xterm@5.5.0/css/xterm.css"
  />
</svelte:head>

<div class="flex flex-col h-screen w-screen">
  <div class="flex-1 overflow-hidden bg-[#1e1e1e]" bind:this={terminalElement}></div>
  <div class="h-[60px] border-t border-[#444]" bind:this={editorElement}></div>
</div>

<style>
  :global(body) {
    margin: 0;
    padding: 0;
    overflow: hidden;
  }
</style>
