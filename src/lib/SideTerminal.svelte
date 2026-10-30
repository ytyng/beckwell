<script lang="ts">
  import { onDestroy, onMount } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import { listen, type UnlistenFn } from '@tauri-apps/api/event';
  import { TerminalSession } from '$lib/terminal-session';
  import { LOCAL_TARGET } from '$lib/tab-spec';
  import { findKeyAction, formatFindCount, initialFindQuery } from '$lib/terminal-find';

  // タブの右に開くサブターミナル。タブと同じ接続先・ディレクトリで、startupCommand を実行しない素のシェルを開く。
  // id はターミナルタブと同じ採番 (start_shell の ID)
  type Props = {
    id: number;
    target: string;
    cwd: string | null;
    generation: number;
    active: boolean;
    onClose: () => void;
  };
  let { id, target, cwd, generation, active, onClose }: Props = $props();

  let host: HTMLDivElement;
  let terminal = $state.raw<TerminalSession | null>(null);
  // start_shell が登録を終える前に close_shell を送ると空振りして PTY が残るので、閉じる時に待つ
  let startPromise: Promise<void> = Promise.resolve();
  let destroyed = false;
  const unlisteners: UnlistenFn[] = [];

  // 検索 (Cmd+F / macOS 以外は Ctrl+F)。強調は xterm の addon-search が描く
  const isMac = typeof navigator !== 'undefined' && /Mac|iPhone|iPad/.test(navigator.platform);
  let findInput = $state<HTMLInputElement>();
  let findOpen = $state(false);
  let findQuery = $state('');
  let findIndex = $state(-1);
  let findCount = $state(0);

  // フォーカスは開いた直後だけ移す (タブが前面に出た時は、チャットの入力欄が受け取る)
  // active は先に読む (terminal?. が null で打ち切られると active を読まず、依存に入らない)
  $effect(() => {
    const visible = active;
    terminal?.setActive(visible);
  });

  onMount(async () => {
    const session = new TerminalSession(id, host);
    terminal = session;
    session.onFindResults = ({ resultIndex, resultCount }) => {
      if (!findOpen) return;
      findIndex = resultIndex;
      findCount = resultCount;
    };
    session.setActive(active);
    // 購読してから起動する (起動直後の出力を取りこぼさない順)
    for (const listening of [
      listen<{ id: number; data: string }>('terminal_output', (event) => {
        if (event.payload.id === id) session.write(event.payload.data);
      }),
      // リモートへの接続に失敗した時は、理由を読めるように閉じずに残す (ターミナルタブと同じ)
      listen<{ id: number; code: number | null }>('terminal_exit', (event) => {
        if (event.payload.id !== id) return;
        if (target !== LOCAL_TARGET && event.payload.code !== 0) {
          session.write(`\r\n[process exited (code ${event.payload.code ?? 'unknown'})]\r\n`);
          return;
        }
        onClose();
      }),
    ]) {
      const unlisten = await listening;
      if (destroyed) unlisten();
      else unlisteners.push(unlisten);
    }
    if (destroyed) return;
    startPromise = session.start(generation, target, 'shell', cwd ?? undefined, true);
    startPromise.catch((e) => session.write(`\r\n[could not start the terminal: ${e}]\r\n`));
    await session.open({ onTitleChange: () => {} });
    if (active && !destroyed) session.focus();
  });

  function runFind(direction: 1 | -1, incremental: boolean) {
    if (!findQuery) {
      terminal?.clearFind();
      findIndex = -1;
      findCount = 0;
      return;
    }
    terminal?.find(findQuery, direction, incremental);
  }

  // 閉じた状態から開く時は、ターミナルの 1 行の選択を検索語にする。開いていれば入力欄を選び直す
  function openFind() {
    if (!findOpen) {
      findQuery = initialFindQuery(terminal?.getSelection() ?? '') ?? findQuery;
      findOpen = true;
      runFind(1, true);
    }
    // 入力欄は findOpen で描かれるので、描かれてから移す
    requestAnimationFrame(() => {
      findInput?.focus();
      findInput?.select();
    });
  }

  function closeFind() {
    if (!findOpen) return;
    findOpen = false;
    findIndex = -1;
    findCount = 0;
    terminal?.clearFind();
    terminal?.focus();
  }

  // キーはこの区画の中で押されたものだけを capture で拾う (xterm の textarea に届く前に止める)。
  // ChatTab の Cmd+F はこの区画の中のキーに反応しないので、二重には開かない
  function handleKeydown(event: KeyboardEvent) {
    if (event.isComposing || event.keyCode === 229) return;
    const action = findKeyAction(event, isMac, findOpen);
    if (!action) return;
    event.preventDefault();
    event.stopPropagation();
    if (action === 'open') openFind();
    else runFind(action === 'next' ? 1 : -1, false);
  }

  // Enter / Shift+Enter で次 / 前、Esc で閉じる。Esc は検索バーの中だけ (ターミナルの Esc はアプリに渡す)
  function handleFindKeydown(event: KeyboardEvent) {
    if (event.isComposing || event.keyCode === 229) return;
    if (event.key === 'Escape') {
      event.preventDefault();
      event.stopPropagation();
      closeFind();
    } else if (event.key === 'Enter' && event.target === findInput) {
      event.preventDefault();
      runFind(event.shiftKey ? -1 : 1, false);
    }
  }

  onDestroy(() => {
    destroyed = true;
    unlisteners.forEach((unlisten) => unlisten());
    terminal?.dispose();
    startPromise.catch(() => {}).then(() => invoke('close_shell', { id })).catch(() => {});
  });
</script>

<div class="absolute inset-0 flex flex-col bg-[#231003]" onkeydowncapture={handleKeydown} role="presentation">
  <header class="flex items-center gap-2 px-3 h-10 shrink-0 bg-[#141414] border-b border-[#333] text-xs text-[#ccc]">
    <span class="shrink-0 font-mono text-[#888]">&gt;_</span>
    {#if target !== LOCAL_TARGET}
      <span class="shrink-0 px-1.5 py-0.5 rounded bg-[#5a3d14] text-[#eee]">{target}</span>
    {/if}
    <span class="truncate min-w-0 flex-1" title={cwd ?? ''}>{cwd ?? '~'}</span>
    <button
      type="button"
      class="shrink-0 w-6 h-6 rounded text-[#999] hover:bg-[#333] hover:text-[#eee]"
      aria-label="Close terminal"
      title="Close terminal"
      onclick={onClose}
      data-annotate="close-side-terminal"
    >×</button>
  </header>
  <div class="relative flex-1 min-h-0" bind:this={host}>
    {#if findOpen}
      <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
      <div class="absolute top-2 right-4 z-20 flex items-center gap-1 rounded border border-[#444] bg-[#1e1e1e] px-2 py-1 text-xs shadow-lg" data-annotate="side-terminal-find-bar" role="search" onkeydown={handleFindKeydown}>
        <input
          bind:this={findInput}
          bind:value={findQuery}
          class="w-48 bg-[#141414] border border-[#333] rounded px-2 py-1 text-[#ddd] focus:outline-none focus:border-[#666]"
          placeholder="Find in terminal"
          spellcheck="false"
          autocomplete="off"
          oninput={(event) => {
            // bind:value の更新より先に呼ばれることがあるので、入力欄の値を直接読む
            findQuery = event.currentTarget.value;
            runFind(1, true);
          }}
        />
        <span class="min-w-14 text-center font-mono {findQuery && findCount === 0 ? 'text-red-400' : 'text-[#999]'}">
          {formatFindCount(findQuery, findIndex, findCount)}
        </span>
        <!-- 押してもフォーカスを入力欄から奪わない (奪うと Enter / Esc が効かなくなる) -->
        <button type="button" class="px-1.5 py-0.5 rounded hover:bg-[#333] text-[#ccc] disabled:opacity-40" title="Previous (Shift+Enter)" disabled={findCount === 0} onmousedown={(e) => e.preventDefault()} onclick={() => runFind(-1, false)}>↑</button>
        <button type="button" class="px-1.5 py-0.5 rounded hover:bg-[#333] text-[#ccc] disabled:opacity-40" title="Next (Enter)" disabled={findCount === 0} onmousedown={(e) => e.preventDefault()} onclick={() => runFind(1, false)}>↓</button>
        <button type="button" class="px-1.5 py-0.5 rounded hover:bg-[#333] text-[#ccc]" title="Close (Esc)" onclick={closeFind}>✕</button>
      </div>
    {/if}
  </div>
</div>
