<script lang="ts">
  // The row of buttons that open and close the tool panes of the front tab
  import { PANE_TITLES, type ToolPaneId } from '$lib/tool-panes';
  import ToolIcon from './ToolIcon.svelte';

  type Tool = { id: ToolPaneId; open: boolean; shortcut?: string; count?: number; alert?: boolean };
  let { tools, onToggle }: { tools: Tool[]; onToggle: (id: ToolPaneId) => void } = $props();
</script>

<!-- Always the same height, whatever the front tab has, so that the terminals keep their rows -->
<div class="flex h-7 shrink-0 items-center justify-end gap-1 px-2 bg-[#141414] border-b border-[#333] text-xs" role="toolbar" aria-label="Tool panes" data-annotate="tool-bar">
  {#each tools as { id, open, shortcut, count = 0, alert = false } (id)}
    <button
      type="button"
      class="relative flex h-5 min-w-7 items-center justify-center gap-1 rounded px-1.5 {open ? 'bg-[#4a4a4a] text-white hover:bg-[#555]' : 'text-[#aaa] hover:bg-[#333] hover:text-white'}"
      title={`${open ? 'Hide' : 'Show'}: ${PANE_TITLES[id]}${shortcut ? ` (${shortcut})` : ''}${alert ? ' (waiting for your answer)' : ''}`}
      aria-label={PANE_TITLES[id]}
      aria-pressed={open}
      onclick={() => onToggle(id)}
      data-annotate="tool-{id}"
    >
      <ToolIcon name={id} />
      {#if count > 0}<span class="rounded-full px-1 text-[10px] leading-4 {alert ? 'bg-[#e7000b] text-white' : 'bg-[#5a3d14] text-[#eee]'}">{count}</span>{/if}
    </button>
  {/each}
</div>
