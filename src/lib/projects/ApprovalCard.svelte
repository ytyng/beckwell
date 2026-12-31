<script lang="ts">
  // Asks the user before an agent starts, or goes on, in a working folder. Above the input box rather than in the conversation,
  // which a restart or /clear empties
  import { visibleText } from '$lib/chat/rule-text';
  import { AGENT_LABELS, LOCAL_TARGET } from '$lib/tab-spec';
  import type { PendingApproval } from './subagents';

  type Props = { approval: PendingApproval; onAnswer: (allow: boolean) => void };
  let { approval, onAnswer }: Props = $props();
</script>

<div class="shrink-0 border-t border-amber-500 bg-[#2a1f0a] px-3 py-2 text-xs" data-annotate="subagent-approval">
  <div class="flex items-start gap-2">
    <div class="flex-1 min-w-0">
      <div class="font-semibold">
        {approval.action === 'start' ? 'Start a sub-agent' : 'Send an instruction to a sub-agent'}: {AGENT_LABELS[approval.agent]}, “{visibleText(approval.title)}”
      </div>
      <div class="mt-1 text-[#ccc]">
        Folder <code class="wrap-anywhere text-amber-200" data-annotate="approval-folder">{visibleText(approval.cwd)}</code>{#if approval.target !== LOCAL_TARGET}{' '}on <span class="text-amber-200">{approval.target}</span>{/if}
        ({approval.enforced ? 'read-only' : approval.readOnly ? 'told to change nothing, but its shell commands can if your permission settings allow it' : 'can change files'})
      </div>
      <div class="mt-1 text-[#999]">
        {#if approval.unasked}
          <span class="font-semibold text-red-300" data-annotate="approval-unasked">{approval.target} skips permission prompts (skipPermissions): it will run commands and change files there without asking you again.</span>
        {:else}
          It follows your own permission settings, not the ones of this tab.
        {/if}
        {approval.remember ? `Allowing it also lets this session use this folder for project ${approval.project}${approval.enforced ? ' read-only' : ''} later without asking.` : ''}
      </div>
    </div>
    <button type="button" class="shrink-0 px-3 py-1 rounded bg-emerald-700 hover:bg-emerald-600 text-white" onclick={() => onAnswer(true)}>Allow</button>
    <button type="button" class="shrink-0 px-3 py-1 rounded bg-[#444] hover:bg-[#555] text-white" onclick={() => onAnswer(false)}>Deny</button>
  </div>
  <!-- In full, never shortened: this is what the agent is told -->
  <pre class="mt-2 max-h-48 overflow-y-auto whitespace-pre-wrap wrap-anywhere rounded bg-[#141414] px-2 py-1 font-mono text-[#ddd]" data-annotate="approval-prompt">{visibleText(approval.prompt, true)}</pre>
</div>
