<script lang="ts">
  import { onDestroy, onMount } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import { listen, type UnlistenFn } from '@tauri-apps/api/event';
  import { TerminalSession } from '$lib/terminal-session';
  import { LOCAL_TARGET } from '$lib/tab-spec';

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

  // フォーカスは開いた直後だけ移す (タブが前面に出た時は、チャットの入力欄が受け取る)
  // active は先に読む (terminal?. が null で打ち切られると active を読まず、依存に入らない)
  $effect(() => {
    const visible = active;
    terminal?.setActive(visible);
  });

  onMount(async () => {
    const session = new TerminalSession(id, host);
    terminal = session;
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

  onDestroy(() => {
    destroyed = true;
    unlisteners.forEach((unlisten) => unlisten());
    terminal?.dispose();
    startPromise.catch(() => {}).then(() => invoke('close_shell', { id })).catch(() => {});
  });
</script>

<div class="absolute inset-0 flex flex-col bg-[#231003]">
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
  <div class="relative flex-1 min-h-0" bind:this={host}></div>
</div>
