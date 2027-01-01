<script lang="ts" module>
  import type { AgentState } from '$lib/chat/waiting';

  export type SubagentLink = { tabId: number; title: string; agent: string; state: AgentState | undefined };

  export const SUBAGENT_STATES: Record<AgentState, { label: string; class: string }> = {
    'needs-answer': { label: 'needs your answer', class: 'text-red-400' },
    working: { label: 'working', class: 'text-amber-300' },
    'needs-prompt': { label: 'idle', class: 'text-green-400' },
    stopped: { label: 'not running', class: 'text-[#888]' },
  };
</script>

<script lang="ts">
  // The open sub-agents of a project tab. Pressing one shows its tab
  type Props = { subagents: SubagentLink[]; onShow: (tabId: number) => void };
  let { subagents, onShow }: Props = $props();
</script>

<div class="flex flex-wrap items-center gap-1.5 px-3 py-1 shrink-0 bg-[#1a1208] border-b border-[#333] text-[11px]" data-annotate="subagent-bar">
  <span class="text-[#888]">Sub-agents</span>
  {#each subagents as subagent (subagent.tabId)}
    {@const state = SUBAGENT_STATES[subagent.state ?? 'stopped']}
    <button
      type="button"
      class="max-w-64 truncate px-1.5 py-0.5 rounded border border-[#333] hover:bg-[#2a2a2a] text-[#ccc]"
      title={`${subagent.title} (${subagent.agent}): ${state.label}. Click to show its tab`}
      onclick={() => onShow(subagent.tabId)}
    >{subagent.title} <span class={state.class}>{state.label}</span></button>
  {/each}
</div>
