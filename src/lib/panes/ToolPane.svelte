<script lang="ts">
  // The frame of a tool pane. Dragging its header moves the pane
  import type { Snippet } from 'svelte';
  import { PANE_TITLES, type Box, type ToolPaneId } from '$lib/tool-panes';
  import ToolIcon from './ToolIcon.svelte';

  type Props = {
    id: ToolPaneId;
    // null while the pane is not shown at all
    box: Box | null;
    visible: boolean;
    detail?: string;
    closeLabel?: string;
    onClose: () => void;
    onDragStart: (event: PointerEvent) => void;
    children: Snippet;
  };
  let { id, box, visible, detail = '', closeLabel, onClose, onDragStart, children }: Props = $props();
</script>

<section
  class="absolute flex flex-col overflow-hidden bg-[#1a1a1a] text-[#d4d4d4] text-xs"
  style={box ? `left: ${box.left}px; top: ${box.top}px; width: ${box.width}px; height: ${box.height}px;` : 'inset: 0;'}
  style:visibility={visible ? 'visible' : 'hidden'}
  aria-label={PANE_TITLES[id]}
  data-tool-pane={id}
>
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <header
    class="flex h-7 shrink-0 cursor-grab touch-none select-none items-center gap-2 ps-2 pe-1 bg-[#141414] border-b border-[#333]"
    title="Drag to move this pane"
    onpointerdown={(event) => {
      if (event.button === 0 && !(event.target as Element).closest('button')) onDragStart(event);
    }}
  >
    <span class="flex text-[#888]"><ToolIcon name={id} /></span>
    <span class="min-w-0 truncate text-[#ccc] {detail ? 'shrink-0' : 'flex-1'}">{PANE_TITLES[id]}</span>
    {#if detail}<span class="min-w-0 flex-1 truncate text-[#777]" title={detail}>{detail}</span>{/if}
    <button type="button" class="size-5 shrink-0 rounded text-[#999] hover:bg-[#333] hover:text-[#eee]" title={closeLabel ?? `Hide ${PANE_TITLES[id]}`} aria-label={closeLabel ?? `Hide ${PANE_TITLES[id]}`} onclick={onClose}>✕</button>
  </header>
  <div class="relative flex min-h-0 flex-1 flex-col">{@render children()}</div>
</section>
