<script lang="ts">
  // The count of tasks running in the background, shown below the input field (modeled on "N background tasks" at the bottom of Claude Code's screen).
  // Pressing it opens the list over the input field (changing the field's height would shift the conversation view)
  import { onDestroy, tick } from 'svelte';
  import type { BackgroundTask } from '$ai-chat/types.ts';
  import { backgroundTasksBreakdown, backgroundTasksLabel, formatRunningTime, taskKind } from './background-tasks';

  // onClose is where focus goes back to when the list is closed while it has focus
  let { tasks, onClose }: { tasks: BackgroundTask[]; onClose?: () => void } = $props();

  let open = $state(false);
  let now = $state(Date.now());
  let panel = $state<HTMLDivElement>();

  // The running time is shown only while the list is open, so tick only then
  $effect(() => {
    if (!open) return;
    now = Date.now();
    const timer = setInterval(() => (now = Date.now()), 1000);
    return () => clearInterval(timer);
  });

  // When opened, move focus to the list. WebKit does not move focus when a button is pressed, so otherwise Esc would
  // not reach the list and would go to the input field or ChatTab's Esc (stopping the reply). Listening on window would steal Esc from other screens (Settings, confirmations,
  // the search bar, completion), so, like the conversation search bar, only take Esc while focus is in the list
  async function toggle() {
    if (open) {
      // The record from before pressing is used only by the click (a click cancelled by pressing and releasing outside must not leave a record for a later Esc)
      const hadFocus = focusedBeforePress || listFocused;
      focusedBeforePress = false;
      close(hadFocus);
      return;
    }
    open = true;
    await tick();
    panel?.focus();
  }

  // Pressing the button (in WebKit) drops the list's focus to body, so remember whether it was in the list before pressing
  let focusedBeforePress = false;
  // By the time it disappears activeElement is already body, so track it with the list's focusin / focusout
  // (when the element is removed, no focusout arrives, so it stays true)
  let listFocused = false;

  function close(hadFocus: boolean) {
    listFocused = false;
    open = false;
    // If focus has moved to another screen (a dialog, another tab), do not take it back
    if (hadFocus) onClose?.();
  }

  // Also when it disappears because the last task finished, return focus to the input field if the list had it
  onDestroy(() => {
    if (open && listFocused) onClose?.();
  });

  function handleKeydown(event: KeyboardEvent) {
    if (!open || event.key !== 'Escape' || event.isComposing) return;
    event.preventDefault();
    event.stopPropagation();
    close(listFocused);
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="relative shrink-0 border-t border-[#333] bg-[#141414] text-[11px]" data-annotate="background-tasks" onkeydown={handleKeydown}>
  {#if open}
    <div bind:this={panel} tabindex="-1" onfocusin={() => (listFocused = true)} onfocusout={(e) => (listFocused = panel?.contains(e.relatedTarget as Node) ?? false)} class="absolute bottom-full left-0 right-0 z-20 max-h-56 overflow-y-auto border-t border-[#444] bg-[#1a1208] shadow-lg focus:outline-none" role="list" aria-label="Background tasks">
      <div class="px-3 py-1 font-semibold text-[#c9a56a]">Background tasks</div>
      {#each tasks as task (task.id)}
        <div class="flex items-center gap-2 px-3 py-1 border-t border-[#333]" role="listitem">
          <span class="bg-dot shrink-0" aria-hidden="true">⏺</span>
          <span class="shrink-0 w-12 text-[#888]">{taskKind(task.type)}</span>
          <span class="flex-1 min-w-0 truncate text-[#ddd]" title={task.description}>{task.description || task.id}</span>
          <span class="shrink-0 font-mono text-[#888]">{formatRunningTime(task.startedAt, now)}</span>
        </div>
      {/each}
    </div>
  {/if}
  <button
    type="button"
    class="flex w-full items-center gap-1.5 px-3 py-0.5 text-left text-[#999] hover:text-[#ddd]"
    title={open ? 'Hide the background tasks' : 'Show the background tasks'}
    aria-expanded={open}
    onpointerdown={() => (focusedBeforePress = listFocused)}
    onclick={toggle}
  >
    <span class="bg-dot" aria-hidden="true">⏺</span>
    <span class="text-[#c9a56a]">{backgroundTasksLabel(tasks)}</span>
    <span class="truncate">· {backgroundTasksBreakdown(tasks)}</span>
    <span class="ms-auto shrink-0 text-[#666]">{open ? '▾ hide' : '▴ show'}</span>
  </button>
</div>

<style>
  .bg-dot {
    color: #c9a56a;
    animation: bg-pulse 1.6s ease-in-out infinite;
  }

  @keyframes bg-pulse {
    0%, 100% {
      opacity: 0.35;
    }
    50% {
      opacity: 1;
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .bg-dot {
      animation: none;
    }
  }
</style>
