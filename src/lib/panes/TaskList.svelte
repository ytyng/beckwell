<script lang="ts">
  // What the agent runs in the background (Claude Code's background commands and agents)
  import { untrack } from 'svelte';
  import type { BackgroundTask } from '$ai-chat/types.ts';
  import { formatRunningTime, taskKind } from '$lib/chat/background-tasks';

  let { tasks, active }: { tasks: BackgroundTask[]; active: boolean } = $props();

  let now = $state(Date.now());
  const ticking = $derived(active && tasks.length > 0);
  $effect(() => {
    if (!ticking) return;
    untrack(() => (now = Date.now()));
    const timer = setInterval(() => (now = Date.now()), 1000);
    return () => clearInterval(timer);
  });
</script>

<div class="flex-1 min-h-0 overflow-y-auto py-1" data-annotate="task-list">
  {#each tasks as task (task.id)}
    <div class="flex items-start gap-2 px-3 py-1">
      <span class="shrink-0 w-12 text-[#888]">{taskKind(task.type)}</span>
      <span class="min-w-0 flex-1 wrap-anywhere text-[#ddd]">{task.description || task.id}</span>
      <span class="shrink-0 font-mono text-[#888]">{formatRunningTime(task.startedAt, now)}</span>
    </div>
  {:else}
    <div class="px-3 py-2 text-[#888]">Nothing is running in the background</div>
  {/each}
</div>
