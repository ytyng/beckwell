<script lang="ts">
  import { SUBAGENT_STATES, type SubagentLink } from '$lib/projects/SubagentBar.svelte';

  let { subagents, onShow }: { subagents: SubagentLink[]; onShow: (tabId: number) => void } = $props();
</script>

<div class="flex-1 min-h-0 overflow-y-auto py-1" data-annotate="subagent-list">
  {#each subagents as subagent (subagent.tabId)}
    {@const state = SUBAGENT_STATES[subagent.state ?? 'stopped']}
    <button type="button" class="flex w-full items-center gap-2 px-3 py-1 text-left hover:bg-[#2a2a2a]" title="Show its tab" onclick={() => onShow(subagent.tabId)}>
      <span class="shrink-0 w-14 text-[#888]">{subagent.agent}</span>
      <span class="min-w-0 flex-1 truncate text-[#ddd]" title={subagent.title}>{subagent.title}</span>
      <span class="shrink-0 {state.class}">{state.label}</span>
    </button>
  {:else}
    <div class="px-3 py-2 text-[#888]">No sub-agents</div>
  {/each}
</div>
