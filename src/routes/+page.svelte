<script lang="ts">
  import { onMount, onDestroy } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import { listen, type UnlistenFn } from '@tauri-apps/api/event';
  import { getCurrentWindow } from '@tauri-apps/api/window';
  import { TerminalSession, TERMINAL_BG_COLOR } from '$lib/terminal-session';

  type TabInfo = { id: number; title: string };
  // startPromise: start_shell が登録を終える前に close_shell を送ると空振りして孤児 PTY が残るため、閉じる時に待つ
  type TabResources = { terminal: TerminalSession; editorSession: any; startPromise: Promise<void> };

  let terminalHost: HTMLDivElement;
  let editorElement: HTMLDivElement;
  let ace: any;
  let editor: any;

  let tabs = $state<TabInfo[]>([]);
  let activeTabId = $state<number | null>(null);
  // ACE・イベント購読・reset_shells が終わるまでタブを作らせない
  let ready = $state(false);
  let destroyed = false;
  // reset_shells の戻り値で初期化する
  let nextTabId = 1;
  let shellGeneration = 0;
  // xterm や ACE のインスタンスは Svelte のプロキシに入れないよう、状態とは別に持つ
  const tabResources = new Map<number, TabResources>();
  const unlisteners: UnlistenFn[] = [];

  // 購読完了を待つ間に破棄されていたら、その場で解除する
  async function subscribe(listening: Promise<UnlistenFn>) {
    const unlisten = await listening;
    if (destroyed) unlisten();
    else unlisteners.push(unlisten);
  }

  async function createTab() {
    if (!ready) return;
    const id = nextTabId++;
    const terminal = new TerminalSession(id, terminalHost);

    // 入力エリアの下書きと undo 履歴をタブごとに分ける
    const editorSession = ace.createEditSession('', 'ace/mode/markdown');
    editorSession.setUseWrapMode(true);

    // xterm の open (モジュール読み込み) を待つ前に Rust へ起動を投げる。
    // 待っている間は Rust に予約が無く、唯一のシェルの終了と重なるとアプリごと終了してしまうため。
    // open 前に届いた出力は TerminalSession が溜めておく
    const startPromise = terminal.start(shellGeneration);
    tabResources.set(id, { terminal, editorSession, startPromise });
    // ID は単調増加なので、閉じたタブの番号が再利用されず表示名が重複しない
    tabs.push({ id, title: `Tab ${id}` });
    activateTab(id);

    try {
      await terminal.open({
        onTitleChange: (title) => {
          const tab = tabs.find((t) => t.id === id);
          if (tab) tab.title = title;
        },
      });
      if (destroyed) {
        // 破棄後なので UI は無い。起動したシェルだけ片付ける
        startPromise.catch(() => {}).then(() => invoke('close_shell', { id }));
        return;
      }
      await startPromise;
    } catch (e) {
      console.error('Failed to start shell:', e);
      removeTab(id);
      // 登録まで済んでから失敗した場合に備えて、Rust 側も片付ける (未登録なら何もしない)
      startPromise.catch(() => {}).then(() => invoke('close_shell', { id }));
    }
  }

  function activateTab(id: number) {
    const next = tabResources.get(id);
    if (!next) return;

    if (activeTabId !== null && activeTabId !== id) {
      tabResources.get(activeTabId)?.terminal.setActive(false);
    }
    next.terminal.setActive(true);
    editor.setSession(next.editorSession);
    activeTabId = id;
    editor.focus();
  }

  function closeTab(id: number) {
    if (tabs.length <= 1) return;
    const resources = tabResources.get(id);
    removeTab(id);
    resources?.startPromise
      .catch(() => {})
      .then(() => invoke('close_shell', { id }));
  }

  // シェル終了時 (Rust からの terminal_exit) とタブを閉じた時の両方から呼ばれる
  function removeTab(id: number) {
    const index = tabs.findIndex((t) => t.id === id);
    if (index === -1) return;

    tabs.splice(index, 1);
    const resources = tabResources.get(id);
    tabResources.delete(id);

    if (activeTabId === id) {
      activeTabId = null;
      const neighbor = tabs[Math.min(index, tabs.length - 1)];
      if (neighbor) activateTab(neighbor.id);
    }

    resources?.terminal.dispose();
    resources?.editorSession.destroy();
  }

  function activateRelativeTab(offset: number) {
    if (tabs.length === 0) return;
    const index = tabs.findIndex((t) => t.id === activeTabId);
    const nextIndex = (index + offset + tabs.length) % tabs.length;
    activateTab(tabs[nextIndex].id);
  }

  function handleMenuAction(action: string) {
    switch (action) {
      case 'new_tab':
        createTab();
        break;
      case 'close_tab':
        if (activeTabId !== null) closeTab(activeTabId);
        break;
      case 'next_tab':
        activateRelativeTab(1);
        break;
      case 'prev_tab':
        activateRelativeTab(-1);
        break;
    }
  }

  // Cmd+1〜8 で N 番目、Cmd+9 で最後のタブ (ブラウザと同じ)
  // xterm や ACE に渡る前に拾うため capture で登録する
  function handleTabShortcut(event: KeyboardEvent) {
    if (!(event.metaKey || event.ctrlKey) || event.shiftKey || event.altKey) return;
    if (!/^[1-9]$/.test(event.key)) return;

    const n = Number(event.key);
    const tab = n === 9 ? tabs[tabs.length - 1] : tabs[n - 1];
    if (!tab) return;

    event.preventDefault();
    event.stopPropagation();
    activateTab(tab.id);
  }

  function sendEditorContent() {
    if (activeTabId === null) return;
    const resources = tabResources.get(activeTabId);
    if (!resources) return;

    const text = resources.editorSession.getValue();
    if (!text.trim()) return;

    // タブが切り替わっても送信元のタブに Enter を送り、そのタブの下書きを消す。
    // 下書きを消すのは Enter まで受け付けられた後で、かつ待っている間に編集されていない場合だけ
    resources.terminal
      .sendInput(text.trimEnd())
      .then(() => new Promise((resolve) => setTimeout(resolve, 200)))
      .then(() => resources.terminal.sendInput('\r'))
      .then(
        () => {
          if (resources.editorSession.getValue() === text) {
            resources.editorSession.setValue('');
          }
        },
        (e) => console.error('Failed to send input:', e),
      );
  }

  onMount(async () => {
    // macOS の WKWebView は最初の描画まで白く、tauri.conf.json の backgroundColor も効かない
    // (wry は WebView への背景色適用を iOS でしか行わない)。
    // ウィンドウは非表示で作り、ダークの画面が描画されてから表示する
    requestAnimationFrame(() => requestAnimationFrame(() => getCurrentWindow().show()));

    // ACE エディタの動的インポート
    ace = await import('ace-builds');
    await import('ace-builds/src-noconflict/mode-markdown');
    await import('ace-builds/src-noconflict/theme-monokai');
    await import('ace-builds/src-noconflict/ext-language_tools');
    await import('ace-builds/src-noconflict/keybinding-vscode');
    if (destroyed) return;

    // ACE エディタの初期化
    editor = ace.edit(editorElement);
    editor.setTheme('ace/theme/monokai');
    editor.setKeyboardHandler('ace/keyboard/vscode');
    editor.setOptions({
      fontSize: '14px',
      showPrintMargin: false,
      enableBasicAutocompletion: true,
      enableLiveAutocompletion: false,
    });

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

    window.addEventListener('keydown', handleTabShortcut, true);

    await subscribe(
      listen<{ id: number; data: string }>('terminal_output', (event) => {
        tabResources.get(event.payload.id)?.terminal.write(event.payload.data);
      }),
    );
    await subscribe(
      listen<{ id: number }>('terminal_exit', (event) => {
        removeTab(event.payload.id);
      }),
    );
    await subscribe(
      listen<string>('menu_action', (event) => {
        handleMenuAction(event.payload);
      }),
    );
    if (destroyed) return;

    const reset = await invoke<{ nextTabId: number; generation: number }>('reset_shells');
    if (destroyed) return;
    nextTabId = reset.nextTabId;
    shellGeneration = reset.generation;
    ready = true;
    try {
      await createTab();
    } catch (e) {
      console.error('Failed to create the first tab:', e);
    }

    if (destroyed) return;

    // ファイルドロップイベントのリスナーを設定
    await subscribe(
      getCurrentWindow().onDragDropEvent((event) => {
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
      }),
    );
  });

  onDestroy(() => {
    destroyed = true;
    ready = false;
    window.removeEventListener('keydown', handleTabShortcut, true);
    unlisteners.forEach((unlisten) => unlisten());
    tabResources.forEach(({ terminal, editorSession }) => {
      terminal.dispose();
      editorSession.destroy();
    });
    editor?.destroy();
  });
</script>

<svelte:head>
  <link
    rel="stylesheet"
    href="https://cdn.jsdelivr.net/npm/@xterm/xterm@5.5.0/css/xterm.css"
  />
</svelte:head>

<div class="flex flex-col h-screen w-screen">
  <div class="flex items-stretch h-8 shrink-0 bg-[#141414] border-b border-[#333] text-xs select-none">
    <div class="flex flex-1 min-w-0 overflow-x-auto">
      {#each tabs as tab, index (tab.id)}
        <div
          class="group flex items-center min-w-0 max-w-[200px] border-r border-[#333] cursor-default {tab.id === activeTabId ? 'text-[#e5e5e5]' : 'text-[#8a8a8a] hover:text-[#c5c5c5] hover:bg-[#1d1d1d]'}"
          style={tab.id === activeTabId ? `background-color: ${TERMINAL_BG_COLOR};` : ''}
          title={tab.title}
        >
          <button
            type="button"
            class="flex items-center gap-1.5 min-w-0 h-full ps-3 pe-1"
            onclick={() => activateTab(tab.id)}
          >
            {#if index < 9}
              <span class="shrink-0 text-[10px] text-[#666]">{index + 1}</span>
            {/if}
            <span class="truncate">{tab.title}</span>
          </button>
          {#if tabs.length > 1}
            <button
              type="button"
              class="shrink-0 w-5 h-5 me-1 rounded text-[#777] hover:bg-[#333] hover:text-[#ddd] {tab.id === activeTabId ? '' : 'opacity-0 group-hover:opacity-100'}"
              aria-label="Close tab"
              onclick={() => closeTab(tab.id)}
            >×</button>
          {/if}
        </div>
      {/each}
    </div>
    <button
      type="button"
      class="shrink-0 w-8 text-base text-[#8a8a8a] hover:text-[#e5e5e5] hover:bg-[#1d1d1d]"
      aria-label="New tab"
      title="New Tab (⌘T)"
      disabled={!ready}
      onclick={() => createTab()}
    >+</button>
  </div>
  <div class="relative flex-1 overflow-hidden" style="background-color: {TERMINAL_BG_COLOR};" bind:this={terminalHost}></div>
  <div class="h-[100px] shrink-0 border-t border-[#444]" bind:this={editorElement}></div>
</div>
