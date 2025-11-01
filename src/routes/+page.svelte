<script lang="ts">
  import { onMount, onDestroy } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import { getCurrentWindow } from '@tauri-apps/api/window';

  let terminalElement: HTMLDivElement;
  let editorElement: HTMLDivElement;
  let terminal: any;
  let editor: any;
  let resizeObserver: ResizeObserver;
  let scrollPollingInterval: ReturnType<typeof setInterval>;
  // let terminalBGColor = '#1e1e1e';
  let terminalBGColor = '#231003';
  let terminalFGColor = '#d4d4d4';

  onMount(async () => {
    // xterm.js の動的インポート
    const { Terminal } = await import('@xterm/xterm');
    const { WebglAddon } = await import('@xterm/addon-webgl');
    const { Unicode11Addon } = await import('@xterm/addon-unicode11');

    // フォントを明示的にロード
    await document.fonts.ready;
    await document.fonts.load('14px "RobotoMono Nerd Font Mono"');

    // Terminal の初期化
    terminal = new Terminal({
      cursorBlink: true,
      fontSize: 14,
      letterSpacing: 0,
      lineHeight: 1.2,
      fontFamily: '"RobotoMono Nerd Font Mono", "RobotoMono Nerd Font", "Roboto Mono", Consolas, "Courier New", monospace',
      theme: {
        background: terminalBGColor,
        foreground: terminalFGColor,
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

    // Shift + Enter を Alt + Enter に変換するキーハンドラー
    terminal.attachCustomKeyEventHandler((event: KeyboardEvent) => {
      // Shift + Enter の場合
      if (
        event.type === 'keydown' &&
        event.key === 'Enter' &&
        event.shiftKey &&
        !event.ctrlKey &&
        !event.altKey &&
        !event.metaKey
      ) {
        // ブラウザのデフォルト動作を停止
        event.preventDefault();
        event.stopPropagation();

        // Alt+Enter のシーケンス (ESC + CR) を送信
        const altEnterSequence = '\x1b\r';
        invoke('terminal_input', { data: altEnterSequence });

        // false を返してデフォルト処理を停止
        return false;
      }

      // その他のキーはデフォルト処理を継続
      return true;
    });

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

    // Command + Enter で送信する処理
    const sendEditorContent = () => {
      const text = editor.getValue();
      if (text.trim()) {
        const trimmedContent = text.trimEnd();
        invoke('terminal_input', { data: trimmedContent });
        setTimeout(() => {
          invoke('terminal_input', { data: '\r' });
          editor.setValue('', -1);
        }, 200);
      }
    };

    // ACE コマンドとして登録
    editor.commands.addCommand({
      name: 'sendInput',
      bindKey: { win: 'Ctrl-Enter', mac: 'Command-Enter' },
      exec: sendEditorContent,
    });

    // DOM イベントリスナーを追加 (Command+Enter の確実な検知のため)
    editorElement.addEventListener('keydown', function(event) {
      if (event.key === 'Enter' && (event.metaKey || event.ctrlKey) && !event.shiftKey && !event.altKey) {
        event.preventDefault();
        event.stopPropagation();
        sendEditorContent();
        return false;
      }
    }, true);

    // Rust から出力を受け取る
    const { listen } = await import('@tauri-apps/api/event');
    listen('terminal_output', (event: any) => {
      terminal.write(event.payload);
    });

    // 1秒ごとに最上部にいたら最下部にスクロールする
    scrollPollingInterval = setInterval(() => {
      if (!terminal) return;

      const buffer = terminal.buffer.active;
      if (buffer.viewportY === 0) {
        terminal.scrollToBottom();
      }
    }, 1000);

    // シェルを起動
    await invoke('start_shell');

    // ファイルドロップイベントのリスナーを設定
    const window = getCurrentWindow();
    await window.onDragDropEvent((event) => {
      if (event.payload.type === 'drop') {
        // ドロップされたファイルのパス配列を取得
        const paths = event.payload.paths;

        // パスにスペースが含まれる場合はクォートで囲む
        const quotedPaths = paths.map(path =>
          path.includes(' ') ? `"${path}"` : path
        );

        // エディタにファイルパスを挿入
        const pathText = quotedPaths.join(' ');
        const currentValue = editor.getValue();
        if (currentValue.trim()) {
          // 既存のテキストがある場合は末尾に追加
          editor.setValue(currentValue + ' ' + pathText, -1);
        } else {
          // 空の場合は新規挿入
          editor.setValue(pathText, -1);
        }

        // カーソルを末尾に移動
        editor.navigateFileEnd();
      }
    });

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
      measurer.style.fontFamily = '"RobotoMono Nerd Font Mono", "RobotoMono Nerd Font", "Roboto Mono", Consolas, "Courier New", monospace';
      measurer.style.fontSize = '14px';
      measurer.style.lineHeight = '1.2';
      measurer.style.whiteSpace = 'pre';
      measurer.textContent = 'M'.repeat(10);

      document.body.appendChild(measurer);
      const rawCharWidth = measurer.getBoundingClientRect().width / 10;
      const rawLineHeight = measurer.getBoundingClientRect().height;
      document.body.removeChild(measurer);

      // 調整係数を適用
      const widthAdjustment = 0.95;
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

  onDestroy(() => {
    if (scrollPollingInterval) {
      clearInterval(scrollPollingInterval);
    }
    if (resizeObserver) {
      resizeObserver.disconnect();
    }
  });
</script>

<svelte:head>
  <link
    rel="stylesheet"
    href="https://cdn.jsdelivr.net/npm/@xterm/xterm@5.5.0/css/xterm.css"
  />
</svelte:head>

<div class="flex flex-col h-screen w-screen">
  <div class="flex-1 overflow-hidden ps-2" style="background-color: {terminalBGColor};" bind:this={terminalElement}></div>
  <div class="h-[100px] border-t border-[#444]" bind:this={editorElement}></div>
</div>
