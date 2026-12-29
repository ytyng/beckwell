<script lang="ts">
  // The input of a tool, in a tool item and in a permission request. A file edit is shown as a diff (CYBERNEURA-DEV-1709), and
  // anything else as JSON. The JSON of an edit can be shown too, so the user can check exactly what they are allowing
  import { COPY_BUTTON_CLASS } from '$ai-chat/copy.ts';
  import { diffRuns, type DiffLineKind, type FileDiff } from './edit-diff';
  import DiffCounts from './DiffCounts.svelte';

  type Props = {
    input: Record<string, unknown>;
    /** What editDiff returned for the input. null: show the JSON */
    diff: FileDiff[] | null;
    /** The classes of the JSON's <pre> (its height differs by place) */
    preClass: string;
  };
  let { input, diff, preClass }: Props = $props();

  let showJson = $state(false);

  const LINE_CLASSES: Record<DiffLineKind, string> = {
    add: 'bg-[#12311d] text-[#a6e3b4]',
    remove: 'bg-[#3a1717] text-[#f3b0b0]',
    same: 'text-[#aaa]',
    gap: 'text-[#7fa3c7]',
    note: 'text-[#888]',
  };
</script>

{#if diff}
  <div class="flex justify-end px-3 pt-1.5">
    <button
      type="button"
      class="rounded px-1.5 py-0.5 text-[11px] text-[#999] hover:bg-[#333] hover:text-[#ddd]"
      aria-pressed={showJson}
      title={showJson ? 'Show the changes as a diff' : 'Show the input as it was sent (JSON)'}
      onclick={() => (showJson = !showJson)}
      data-find-ignore
    >{showJson ? 'Diff' : 'JSON'}</button>
  </div>
{/if}
{#if diff && !showJson}
  <div class="max-h-96 overflow-y-auto" data-annotate="edit-diff">
    {#each diff as file}
      <div class="flex items-baseline gap-2 px-3 py-1 font-mono">
        <!-- pre-wrap: two paths that differ only in spaces must not look the same to the user who allows one of them -->
        <span class="min-w-0 whitespace-pre-wrap wrap-anywhere text-[#ccc]">{file.path}</span>
        {#if file.notes.length > 0}<span class="whitespace-pre-wrap wrap-anywhere text-[#e0b36a]">{file.notes.join(' · ')}</span>{/if}
        <DiffCounts files={[file]} />
      </div>
      {#if file.lines.length > 0}
        <div class="code-block">
          <!-- One line in the source: whitespace inside <pre> would be shown and copied -->
          <pre class="px-3 pb-2">{#each diffRuns(file.lines) as run}<span class="block {LINE_CLASSES[run.kind]}">{run.text}</span>{/each}</pre>
          <button type="button" class={COPY_BUTTON_CLASS} title="Copy" aria-label="Copy"></button>
        </div>
      {/if}
    {/each}
  </div>
{:else}
  <div class="code-block">
    <pre class={preClass}>{JSON.stringify(input, null, 2)}</pre>
    <button type="button" class={COPY_BUTTON_CLASS} title="Copy" aria-label="Copy"></button>
  </div>
{/if}
