<script lang="ts">
  import { onDestroy, onMount } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import { listen, type UnlistenFn } from '@tauri-apps/api/event';
  import { TerminalSession } from '$lib/terminal-session';
  import { LOCAL_TARGET } from '$lib/tab-spec';
  import { findKeyAction, formatFindCount, initialFindQuery } from '$lib/terminal-find';

  // The sub-terminal opened to the right of a tab. It opens a bare shell that does not run startupCommand, with the same target and directory as the tab.
  // id is numbered the same way as terminal tabs (the start_shell ID)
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
  // Sending close_shell before start_shell has finished registering misses and leaves the PTY behind, so wait for it when closing
  let startPromise: Promise<void> = Promise.resolve();
  let destroyed = false;
  const unlisteners: UnlistenFn[] = [];

  // Search (Cmd+F / Ctrl+F outside macOS). The highlight is drawn by xterm's addon-search
  const isMac = typeof navigator !== 'undefined' && /Mac|iPhone|iPad/.test(navigator.platform);
  let findInput = $state<HTMLInputElement>();
  let findOpen = $state(false);
  let findQuery = $state('');
  let findIndex = $state(-1);
  let findCount = $state(0);

  // Move focus only right after opening (when the tab comes to the front, the chat input box receives it)
  // Read active first (if terminal?. stops at null, active is not read and does not become a dependency)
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
    // Subscribe, then start (in this order so that output right after the start is not missed)
    for (const listening of [
      listen<{ id: number; data: string }>('terminal_output', (event) => {
        if (event.payload.id === id) session.write(event.payload.data);
      }),
      // If connecting to the remote fails, keep it open so that the reason can be read (same as terminal tabs)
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

  // When opening from the closed state, use a one-line selection in the terminal as the search term. If already open, reselect the input box
  function openFind() {
    if (!findOpen) {
      findQuery = initialFindQuery(terminal?.getSelection() ?? '') ?? findQuery;
      findOpen = true;
      runFind(1, true);
    }
    // The input box is drawn by findOpen, so move focus after it is drawn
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

  // Pick up with capture only the keys pressed inside this pane (stop them before they reach xterm's textarea).
  // ChatTab's Cmd+F does not react to keys inside this pane, so it does not open twice
  function handleKeydown(event: KeyboardEvent) {
    if (event.isComposing || event.keyCode === 229) return;
    const action = findKeyAction(event, isMac, findOpen);
    if (!action) return;
    event.preventDefault();
    event.stopPropagation();
    if (action === 'open') openFind();
    else runFind(action === 'next' ? 1 : -1, false);
  }

  // Enter / Shift+Enter go to the next / previous match, Esc closes. Esc only inside the search bar (Esc in the terminal is passed to the app)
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
            // This can be called before bind:value updates, so read the input box's value directly
            findQuery = event.currentTarget.value;
            runFind(1, true);
          }}
        />
        <span class="min-w-14 text-center font-mono {findQuery && findCount === 0 ? 'text-red-400' : 'text-[#999]'}">
          {formatFindCount(findQuery, findIndex, findCount)}
        </span>
        <!-- Pressing it does not take focus away from the input box (if it did, Enter / Esc would stop working) -->
        <button type="button" class="px-1.5 py-0.5 rounded hover:bg-[#333] text-[#ccc] disabled:opacity-40" title="Previous (Shift+Enter)" disabled={findCount === 0} onmousedown={(e) => e.preventDefault()} onclick={() => runFind(-1, false)}>↑</button>
        <button type="button" class="px-1.5 py-0.5 rounded hover:bg-[#333] text-[#ccc] disabled:opacity-40" title="Next (Enter)" disabled={findCount === 0} onmousedown={(e) => e.preventDefault()} onclick={() => runFind(1, false)}>↓</button>
        <button type="button" class="px-1.5 py-0.5 rounded hover:bg-[#333] text-[#ccc]" title="Close (Esc)" onclick={closeFind}>✕</button>
      </div>
    {/if}
  </div>
</div>
