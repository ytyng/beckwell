<script lang="ts" module>
  export type MenuItem = { label: string; run: () => void };
</script>

<script lang="ts">
  import { onMount } from 'svelte';

  // x, y: where the pointer is in the window
  let { x, y, items, onClose }: { x: number; y: number; items: MenuItem[]; onClose: () => void } = $props();

  let menu: HTMLDivElement;
  let position = $state({ left: 0, top: 0 });

  onMount(() => {
    const before = document.activeElement;
    position = { left: Math.max(0, Math.min(x, window.innerWidth - menu.offsetWidth - 4)), top: Math.max(0, Math.min(y, window.innerHeight - menu.offsetHeight - 4)) };
    menu.querySelector('button')?.focus({ preventScroll: true });
    return () => {
      // Unless what was chosen has moved the focus
      if (before instanceof HTMLElement && (document.activeElement === null || document.activeElement === document.body)) before.focus({ preventScroll: true });
    };
  });

  function handleKeydown(event: KeyboardEvent) {
    const step = { ArrowDown: 1, ArrowUp: -1 }[event.key];
    if (event.key === 'Escape' || event.key === 'Tab') onClose();
    else if (step) {
      const buttons = [...menu.querySelectorAll('button')];
      buttons[(buttons.indexOf(document.activeElement as HTMLButtonElement) + step + buttons.length) % buttons.length].focus();
    } else return;
    event.preventDefault();
    event.stopPropagation();
  }
</script>

<svelte:window onblur={onClose} onresize={onClose} onpointerdowncapture={(event) => !menu.contains(event.target as Node) && onClose()} />

<!-- Above everything: a pane clips what sticks out of it, but not what is fixed -->
<div bind:this={menu} class="fixed z-50 min-w-48 rounded border border-[#444] bg-[#222] py-1 text-xs text-[#ddd] shadow-lg" style:left="{position.left}px" style:top="{position.top}px" role="menu" tabindex="-1" onkeydown={handleKeydown} data-annotate="context-menu">
  {#each items as item (item.label)}
    <button
      type="button"
      role="menuitem"
      class="block w-full px-3 py-1 text-left hover:bg-[#3a3a3a] focus:bg-[#3a3a3a] focus:outline-none"
      onclick={() => {
        onClose();
        item.run();
      }}>{item.label}</button>
  {/each}
</div>
