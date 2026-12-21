<script lang="ts">
  // The ⋮ menu at the right end of the chat tab header (left of the activity indicator).
  // Holds the summary bar toggle, model switching, and Restart (the model selector and Restart button
  // that used to sit in the header were moved here, because a crowded header squeezed the cwd field).
  // The state belongs to the parent, so it is not changed here; requests go through callbacks
  import type { ModelChoice } from '$ai-chat/types.ts';

  type Props = {
    // Models the agent can choose. If empty, the model items are not shown (Codex)
    models: ModelChoice[];
    // The selected model. Empty means the default model. Shown as selected even if it is not in the list (it is passed to --model on the next start)
    model: string;
    onModelChange: (model: string) => void;
    modelDisabled?: boolean;
    // Whether the summary bar (the strip below the tab bar) is shown. If summaryAvailable is false (tabSummary disabled in config.yaml),
    // the item is shown but cannot be pressed (so it is clear what needs enabling to use it)
    summaryBar: boolean;
    summaryAvailable: boolean;
    onToggleSummaryBar: () => void;
    // The Restart / Start item. Not shown when showRestart is false (while the persistent session can be reconnected)
    showRestart: boolean;
    restartLabel: string;
    restartTitle?: string;
    restartDisabled?: boolean;
    onRestart: () => void;
  };
  let {
    models,
    model,
    onModelChange,
    modelDisabled = false,
    summaryBar,
    summaryAvailable,
    onToggleSummaryBar,
    showRestart,
    restartLabel,
    restartTitle,
    restartDisabled = false,
    onRestart,
  }: Props = $props();

  let open = $state(false);
  let root = $state<HTMLElement | null>(null);
  let trigger = $state<HTMLButtonElement | null>(null);
  let panel = $state<HTMLElement | null>(null);
  const unlistedModel = $derived(model !== '' && !models.some((choice) => choice.value === model));

  // Items that can be pressed (targets of key navigation)
  function enabledItems(): HTMLButtonElement[] {
    return Array.from(panel?.querySelectorAll<HTMLButtonElement>('button:not(:disabled)') ?? []);
  }

  // When opened, move focus to the first item (like a native select, so it can be operated with keys alone)
  $effect(() => {
    if (open) enabledItems()[0]?.focus();
  });

  // Close. When closed by key or by choosing an item, return focus to the ⋮ button (so focus does not fall to body when the items disappear).
  // When closed by clicking outside, do not return it (do not get in the way of moving to what was clicked)
  function close(restoreFocus: boolean) {
    open = false;
    if (restoreFocus) trigger?.focus();
  }

  // Close once an item is chosen. The switch is requested from the parent (no state is held here)
  function choose(action: () => void) {
    close(true);
    action();
  }

  // Close when clicking outside the menu (watched on mousedown; with click, it would close only after the outside button was pressed)
  function onWindowMouseDown(event: MouseEvent) {
    if (open && root && !root.contains(event.target as Node)) close(false);
  }

  function onWindowKeyDown(event: KeyboardEvent) {
    if (open && event.key === 'Escape') {
      event.preventDefault();
      close(true);
    }
  }

  // Move between items with the up/down arrows (and Home / End). Wraps around at the ends
  function onPanelKeyDown(event: KeyboardEvent) {
    const items = enabledItems();
    if (items.length === 0) return;
    const index = items.indexOf(document.activeElement as HTMLButtonElement);
    let next: number;
    if (event.key === 'ArrowDown') next = (index + 1) % items.length;
    else if (event.key === 'ArrowUp') next = (index - 1 + items.length) % items.length;
    else if (event.key === 'Home') next = 0;
    else if (event.key === 'End') next = items.length - 1;
    else return;
    event.preventDefault();
    items[next].focus();
  }

  // Close when focus leaves the menu, e.g. with Tab (do not leave it open in the background)
  function onFocusOut(event: FocusEvent) {
    if (open && root && !(event.relatedTarget instanceof Node && root.contains(event.relatedTarget))) open = false;
  }

  const itemClass = 'flex items-center gap-2 w-full px-3 py-1.5 text-left text-[#ddd] hover:bg-[#333] disabled:opacity-40 disabled:hover:bg-transparent';
</script>

<svelte:window onmousedown={onWindowMouseDown} onkeydown={onWindowKeyDown} />

<div class="relative shrink-0" bind:this={root} onfocusout={onFocusOut} data-annotate="chat-menu">
  <button
    type="button"
    bind:this={trigger}
    class="flex items-center justify-center w-7 h-7 rounded text-base leading-none {open ? 'bg-[#4a4a4a] text-white' : 'bg-[#333] hover:bg-[#444] text-[#ccc]'}"
    title="More actions"
    aria-label="More actions"
    aria-haspopup="menu"
    aria-expanded={open}
    onclick={() => (open ? close(false) : (open = true))}
  >⋮</button>
  {#if open}
    <div
      class="absolute right-0 top-full mt-1 z-30 min-w-48 py-1 rounded border border-[#444] bg-[#1e1e1e] shadow-lg shadow-black/50 text-xs whitespace-nowrap"
      role="menu"
      tabindex="-1"
      bind:this={panel}
      onkeydown={onPanelKeyDown}
    >
      <button
        type="button"
        class={itemClass}
        role="menuitemcheckbox"
        aria-checked={summaryBar}
        disabled={!summaryAvailable}
        title={summaryAvailable
          ? 'Show the tab summary in a line under the tab bar (for this run only; config.yaml is not changed)'
          : 'Enable tabSummary in config.yaml to use the summaries'}
        onclick={() => choose(onToggleSummaryBar)}
      >
        <span class="shrink-0 w-4 text-center" aria-hidden="true">{summaryBar ? '✓' : ''}</span>
        <span>Show summary bar</span>
      </button>
      {#if models.length > 0}
        <div class="my-1 border-t border-[#333]" role="separator"></div>
        <div class="px-3 py-1 text-[#777]">Model</div>
        {#each [{ value: '', label: 'default model' }, ...models] as choice (choice.value)}
          <button
            type="button"
            class={itemClass}
            role="menuitemradio"
            aria-checked={model === choice.value}
            disabled={modelDisabled}
            onclick={() => choose(() => onModelChange(choice.value))}
          >
            <span class="shrink-0 w-4 text-center" aria-hidden="true">{model === choice.value ? '✓' : ''}</span>
            <span>{choice.label}</span>
          </button>
        {/each}
        {#if unlistedModel}
          <!-- When a model not in the list is selected (e.g. carried over from another tab). Shown so the selection is visible -->
          <button type="button" class={itemClass} role="menuitemradio" aria-checked="true" disabled={modelDisabled} onclick={() => close(true)}>
            <span class="shrink-0 w-4 text-center" aria-hidden="true">✓</span>
            <span>{model}</span>
          </button>
        {/if}
      {/if}
      {#if showRestart}
        <div class="my-1 border-t border-[#333]" role="separator"></div>
        <button type="button" class={itemClass} role="menuitem" disabled={restartDisabled} title={restartTitle} onclick={() => choose(onRestart)}>
          <span class="shrink-0 w-4" aria-hidden="true"></span>
          <span>{restartLabel}</span>
        </button>
      {/if}
    </div>
  {/if}
</div>
