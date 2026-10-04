<script lang="ts">
  import { onMount, onDestroy } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import { listen, type UnlistenFn } from '@tauri-apps/api/event';
  import { getCurrentWindow } from '@tauri-apps/api/window';
  import { TerminalSession, TERMINAL_BG_COLOR } from '$lib/terminal-session';
  import { showWindowAfterFirstPaint } from '$lib/show-window';
  import ChatTab from '$lib/ChatTab.svelte';

  // chat: Claude Code と JSON でやりとりするチャット / terminal: xterm のシェル
  type TabKind = 'chat' | 'terminal';
  type TabInfo = { id: number; title: string; kind: TabKind };
  // startPromise: start_shell が登録を終える前に close_shell を送ると空振りして孤児 PTY が残るため、閉じる時に待つ
  type TerminalResources = { terminal: TerminalSession; editorSession: any; startPromise: Promise<void> };

  let terminalHost: HTMLDivElement;
  let editorElement: HTMLDivElement;
  let ace: any;
  let editor: any;
  // ターミナルタブが前面に無い間、入力エリアに差しておく空のセッション (閉じたタブのセッションを参照させない)
  let idleEditorSession: any;

  let tabs = $state<TabInfo[]>([]);
  let activeTabId = $state<number | null>(null);
  // ACE・イベント購読・reset_shells / claude_reset が終わるまでタブを作らせない
  let ready = $state(false);
  let destroyed = false;
  // reset_shells の戻り値で初期化する
  let nextTabId = 1;
  let shellGeneration = 0;
  // claude_reset の戻り値で初期化する
  let nextClaudeProcessId = 1;
  let claudeGeneration = $state(0);
  // xterm や ACE のインスタンスは Svelte のプロキシに入れないよう、状態とは別に持つ
  const terminalResources = new Map<number, TerminalResources>();
  // チャットタブのコンポーネント (ファイルのドロップを渡す先)
  const chatTabs: Record<number, ChatTab | undefined> = {};
  const unlisteners: UnlistenFn[] = [];

  // 購読完了を待つ間に破棄されていたら、その場で解除する
  async function subscribe(listening: Promise<UnlistenFn>) {
    const unlisten = await listening;
    if (destroyed) unlisten();
    else unlisteners.push(unlisten);
  }

  function createChatTab() {
    if (!ready) return;
    const id = nextTabId++;
    tabs.push({ id, title: `Chat ${id}`, kind: 'chat' });
    activateTab(id);
  }

  async function createTerminalTab() {
    if (!ready) return;
    const id = nextTabId++;
    const terminal = new TerminalSession(id, terminalHost);

    // 入力エリアの下書きと undo 履歴をタブごとに分ける
    const editorSession = ace.createEditSession('', 'ace/mode/markdown');
    editorSession.setUseWrapMode(true);

    // xterm の open (モジュール読み込み) を待たずに Rust へ起動を投げる。
    // open 前に届いた出力は TerminalSession が溜めておく
    const startPromise = terminal.start(shellGeneration);
    terminalResources.set(id, { terminal, editorSession, startPromise });
    // ID は単調増加なので、閉じたタブの番号が再利用されず表示名が重複しない
    tabs.push({ id, title: `Tab ${id}`, kind: 'terminal' });
    activateTab(id);

    try {
      await terminal.open({
        onTitleChange: (title) => setTabTitle(id, title),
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

  function setTabTitle(id: number, title: string) {
    const tab = tabs.find((t) => t.id === id);
    if (tab) tab.title = title;
  }

  function activateTab(id: number | null) {
    if (activeTabId !== null && activeTabId !== id) {
      terminalResources.get(activeTabId)?.terminal.setActive(false);
    }
    activeTabId = id;

    // チャットタブは自分の入力欄を持ち、前面に出た時に自分でフォーカスする
    const next = id === null ? undefined : terminalResources.get(id);
    if (next) {
      next.terminal.setActive(true);
      editor.setSession(next.editorSession);
      editor.focus();
    } else {
      editor.setSession(idleEditorSession);
    }
  }

  function closeTab(id: number) {
    const resources = terminalResources.get(id);
    removeTab(id);
    // チャットタブの claude は、コンポーネントが破棄される時に自分で止める
    resources?.startPromise
      .catch(() => {})
      .then(() => invoke('close_shell', { id }));
  }

  // シェル終了時 (Rust からの terminal_exit) とタブを閉じた時の両方から呼ばれる。
  // 最後のタブを取り除いた後は、タブが 1 つも無い状態になる (アプリは終了しない)
  function removeTab(id: number) {
    const index = tabs.findIndex((t) => t.id === id);
    if (index === -1) return;

    tabs.splice(index, 1);
    const resources = terminalResources.get(id);
    terminalResources.delete(id);
    delete chatTabs[id];

    if (activeTabId === id) {
      const neighbor = tabs[Math.min(index, tabs.length - 1)];
      activateTab(neighbor ? neighbor.id : null);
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
      case 'new_chat_tab':
        createChatTab();
        break;
      case 'new_terminal_tab':
        createTerminalTab();
        break;
      case 'close_tab':
        // 閉じるタブが無い時は、ウィンドウを閉じる操作と同じくアプリを隠す
        if (activeTabId !== null) closeTab(activeTabId);
        else invoke('hide_app');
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
    const resources = terminalResources.get(activeTabId);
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
    showWindowAfterFirstPaint();

    // ACE エディタの動的インポート
    ace = await import('ace-builds');
    await import('ace-builds/src-noconflict/mode-markdown');
    await import('ace-builds/src-noconflict/theme-monokai');
    await import('ace-builds/src-noconflict/ext-language_tools');
    await import('ace-builds/src-noconflict/keybinding-vscode');
    if (destroyed) return;

    // ACE エディタの初期化
    editor = ace.edit(editorElement);
    idleEditorSession = editor.getSession();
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
        terminalResources.get(event.payload.id)?.terminal.write(event.payload.data);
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
    const claudeReset = await invoke<{ highestId: number; generation: number }>('claude_reset');
    if (destroyed) return;
    nextTabId = reset.nextTabId;
    shellGeneration = reset.generation;
    nextClaudeProcessId = claudeReset.highestId + 1;
    claudeGeneration = claudeReset.generation;
    ready = true;
    createChatTab();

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

          const pathText = quotedPaths.join(' ');
          const chatTab = activeTabId === null ? undefined : chatTabs[activeTabId];
          if (chatTab) {
            chatTab.insertText(pathText);
            return;
          }
          if (activeTabId === null) return;

          // ターミナルタブの入力エリアにファイルパスを挿入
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
    terminalResources.forEach(({ terminal, editorSession }) => {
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
            {#if tab.kind === 'terminal'}
              <span class="shrink-0 font-mono text-[10px] text-[#666]">&gt;_</span>
            {/if}
            <span class="truncate">{tab.title}</span>
          </button>
          <button
            type="button"
            class="shrink-0 w-5 h-5 me-1 rounded text-[#777] hover:bg-[#333] hover:text-[#ddd] {tab.id === activeTabId ? '' : 'opacity-0 group-hover:opacity-100'}"
            aria-label="Close tab"
            onclick={() => closeTab(tab.id)}
          >×</button>
        </div>
      {/each}
    </div>
    <button
      type="button"
      class="shrink-0 w-8 text-base text-[#8a8a8a] hover:text-[#e5e5e5] hover:bg-[#1d1d1d]"
      aria-label="New chat tab"
      title="New Chat Tab (⌘T)"
      disabled={!ready}
      onclick={createChatTab}
    >+</button>
    <button
      type="button"
      class="shrink-0 w-8 font-mono text-[#8a8a8a] hover:text-[#e5e5e5] hover:bg-[#1d1d1d]"
      aria-label="New terminal tab"
      title="New Terminal Tab (⇧⌘T)"
      disabled={!ready}
      onclick={createTerminalTab}
    >&gt;_</button>
  </div>
  <!-- ターミナルと入力エリアは常に同じ大きさで置いたままにし、チャットタブと空の画面はその上に重ねる。
       前面のタブの種類で入力エリアを出し入れすると、裏にあるターミナルの cols / rows が変わってしまう。
       重ねる側に z-index が要るのは、ACE のガター (z-index: 4) が上に透けて出るため -->
  <div class="relative flex flex-col flex-1 min-h-0">
    <div class="relative flex-1 overflow-hidden" style="background-color: {TERMINAL_BG_COLOR};" bind:this={terminalHost}></div>
    <div class="h-[100px] shrink-0 border-t border-[#444]" bind:this={editorElement}></div>
    {#each tabs as tab (tab.id)}
      {#if tab.kind === 'chat'}
        <ChatTab
          bind:this={chatTabs[tab.id]}
          active={tab.id === activeTabId}
          generation={claudeGeneration}
          allocateProcessId={() => nextClaudeProcessId++}
          onTitleChange={(title) => setTabTitle(tab.id, title)}
        />
      {/if}
    {/each}
    {#if ready && tabs.length === 0}
      <div
        class="absolute inset-0 z-10 flex flex-col items-center justify-center gap-3 text-sm text-[#8a8a8a]"
        style="background-color: {TERMINAL_BG_COLOR};"
      >
        <button type="button" class="px-4 py-2 rounded bg-[#333] hover:bg-[#444] text-[#eee]" onclick={createChatTab}>
          New Chat Tab <span class="ms-2 text-[#999]">⌘T</span>
        </button>
        <button type="button" class="px-4 py-2 rounded bg-[#333] hover:bg-[#444] text-[#eee]" onclick={createTerminalTab}>
          New Terminal Tab <span class="ms-2 text-[#999]">⇧⌘T</span>
        </button>
      </div>
    {/if}
  </div>
</div>
