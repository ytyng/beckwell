<script lang="ts">
  // The queue of instructions sent while waiting for a reply. Editable until sent; ↑+ merges one into the instruction above.
  // The queue is the parent's state, so it is not changed here; requests go through callbacks
  import ChatActionIcon from './ChatActionIcon.svelte';
  import { HOLD_TEXT, hasSendable, pauseText, rowsFor, type Pause, type QueuedMessage } from './queue';

  type Props = {
    queue: QueuedMessage[];
    // Why nothing can be sent now
    pause: Pause | null;
    onEdit: (index: number, text: string) => void;
    onMerge: (index: number) => void;
    onRemove: (index: number) => void;
    onResume: () => void;
  };
  let { queue, pause, onEdit, onMerge, onRemove, onResume }: Props = $props();
  const held = $derived(queue.filter((entry) => entry.held).length);
</script>

<div class="shrink-0 border-t border-[#444] bg-[#1a1208] text-xs" data-annotate="message-queue">
  <div class="flex items-center gap-2 px-3 py-1 text-[#999]">
    <span class="font-semibold text-[#c9a56a]">Queued ({queue.length})</span>
    {#if held > 0}
      <span class="shrink-0 text-amber-400" title="Messages that were waiting when the agent was stopped or restarted are not sent by themselves">{held} held</span>
    {/if}
    {#if held > 0 || pause === 'sessions'}
      <button type="button" class="px-2 py-0.5 rounded bg-[#5a3d14] hover:bg-[#6d4a19] text-white" title="Resume: send all the queued messages in order when the agent is idle" aria-label="Resume" onclick={onResume}><ChatActionIcon name="resume" /></button>
    {/if}
    <span class="min-w-0">{hasSendable(queue) ? pauseText(pause) : 'sent when you press Resume, or after your next message'}</span>
  </div>
  <div class="max-h-56 overflow-y-auto">
    {#each queue as entry, index (entry.id)}
      <div class="flex items-start gap-1 px-3 py-1 border-t border-[#333]">
        <span class="shrink-0 w-4 pt-1 text-right font-mono text-[#666]" aria-hidden="true">{index + 1}</span>
        <div class="flex-1 min-w-0">
          {#if entry.held}<div class="text-amber-400" data-annotate="held-reason">{HOLD_TEXT[entry.held]}</div>{/if}
          <textarea
            class="block w-full resize-y rounded border border-[#333] bg-[#141414] px-2 py-1 font-mono text-[#ddd] focus:outline-none focus:border-[#666]"
            rows={rowsFor(entry.text)}
            aria-label="Queued message {index + 1}"
            spellcheck="false"
            value={entry.text}
            oninput={(event) => onEdit(index, event.currentTarget.value)}
          ></textarea>
        </div>
        <button
          type="button"
          class="shrink-0 px-1.5 py-0.5 rounded hover:bg-[#333] text-[#ccc] disabled:opacity-30"
          title="Append to the message above"
          aria-label="Append queued message {index + 1} to the one above"
          disabled={index === 0}
          onclick={() => onMerge(index)}
        >↑+</button>
        <button
          type="button"
          class="shrink-0 px-1.5 py-0.5 rounded hover:bg-[#333] text-[#ccc]"
          title="Remove"
          aria-label="Remove queued message {index + 1}"
          onclick={() => onRemove(index)}
        >✕</button>
      </div>
    {/each}
  </div>
</div>
