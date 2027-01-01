<script lang="ts">
  // One file of the explorer: in the preview pane of a tab, or in a window of its own (routes/preview). Markdown can be edited
  import { onDestroy, untrack } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import { openUrl } from '@tauri-apps/plugin-opener';
  import { handleCopyClick } from '$ai-chat/copy.ts';
  import { isExternalLink, LINK_ATTRIBUTE } from '$ai-chat/markdown.ts';
  import { LOCAL_TARGET } from '$lib/tab-spec';
  import Markdown from '$lib/chat/Markdown.svelte';
  import ToolIcon from '$lib/panes/ToolIcon.svelte';
  import MarkdownEditor from './MarkdownEditor.svelte';
  import { decodeText, editable, fileText, imageType, previewKind } from './files';
  import { readCsv, readXlsx, type Sheet } from './xlsx';

  type Props = {
    // The connection target the file is on
    target: string;
    // The folder path is relative to. null: the projects folder
    base: string | null;
    path: string;
    // Changes when the file may have changed (a turn ended)
    revision?: number;
  };
  let { target, base, path, revision = 0 }: Props = $props();

  type Preview =
    | { kind: 'loading' }
    | { kind: 'markdown'; text: string; large: boolean }
    | { kind: 'text'; text: string }
    | { kind: 'image' | 'pdf'; url: string }
    | { kind: 'sheets'; sheets: Sheet[] }
    | { kind: 'none'; reason: string };

  // What project_file_write takes
  const EDIT_MAX_BYTES = 4 * 1024 * 1024;

  const local = $derived(target === LOCAL_TARGET);
  const name = $derived(path.split('/').at(-1) ?? path);
  let preview = $state<Preview>({ kind: 'loading' });
  let sheetIndex = $state(0);
  let error = $state('');
  // Answers to earlier requests are dropped
  let reading = 0;
  let objectUrl: string | null = null;

  // ---- Editing (Markdown) ----
  let editing = $state(false);
  // The file as it was read. Saving fails when it is no longer what is on the disk
  let original = $state('');
  const form = $derived(editable(original));
  let draft = $state('');
  let saving = $state(false);
  // Counts up to make the editor again with another text
  let editorSerial = $state(0);
  const dirty = $derived(preview.kind === 'markdown' && draft !== form.text);
  // What the user was about to do when told about the unsaved edits
  let leaving = $state.raw<(() => void) | null>(null);

  function releaseUrl() {
    if (objectUrl) URL.revokeObjectURL(objectUrl);
    objectUrl = null;
  }

  function take(text: string) {
    original = text;
    draft = editable(text).text;
    editorSerial++;
  }

  async function load(): Promise<Preview> {
    const kind = previewKind(path);
    if (kind === 'none') return { kind: 'none', reason: 'This kind of file has no preview' };
    const bytes = new Uint8Array(await invoke<ArrayBuffer>('project_file_read', { target, folder: base, path }));
    // The type is given here, never taken from the file, so that nothing is shown as a web page
    if (kind === 'image' || kind === 'pdf') {
      return { kind, url: URL.createObjectURL(new Blob([bytes], { type: kind === 'pdf' ? 'application/pdf' : imageType(path) })) };
    }
    if (kind === 'xlsx') return { kind: 'sheets', sheets: await readXlsx(bytes) };
    if (kind === 'markdown') {
      const text = fileText(bytes);
      return text === null ? { kind: 'none', reason: 'This file is not text' } : { kind, text, large: bytes.length > EDIT_MAX_BYTES };
    }
    const text = decodeText(bytes);
    if (text === null) return { kind: 'none', reason: 'This file is not text' };
    if (kind === 'csv' || kind === 'tsv') return { kind: 'sheets', sheets: [readCsv(text, kind === 'csv' ? ',' : '\t')] };
    return { kind: 'text', text };
  }

  // keep: the same file again, so what is shown stays until it is read
  async function show(keep: boolean) {
    const request = ++reading;
    error = '';
    if (!keep) {
      preview = { kind: 'loading' };
      sheetIndex = 0;
      editing = false;
      leaving = null;
    }
    const next = await load().catch((e): Preview => ({ kind: 'none', reason: e instanceof Error ? e.message : String(e) }));
    const url = 'url' in next ? next.url : null;
    // Edits begun while it was read stay
    if (request !== reading || (keep && (dirty || saving))) {
      if (url) URL.revokeObjectURL(url);
      return;
    }
    // Deleted or unreachable for a moment: the editor stays as it is
    if (editing && next.kind === 'none') {
      error = next.reason;
      return;
    }
    releaseUrl();
    objectUrl = url;
    if (next.kind === 'markdown' && (preview.kind !== 'markdown' || next.text !== original)) take(next.text);
    preview = next;
  }

  /** Reads the file again, unless that would lose something: unsaved edits, or the page of a PDF */
  export function refresh() {
    if (!dirty && !saving && preview.kind !== 'pdf') void show(true);
  }

  /** Also while saving: the save can still fail */
  export function isDirty(): boolean {
    return dirty || saving;
  }

  /** Runs then now, or once the user has decided about the unsaved edits */
  export function leave(then: () => void) {
    if (dirty || saving) leaving = then;
    else then();
  }

  async function save(): Promise<boolean> {
    if (!dirty || saving) return !dirty;
    const text = draft;
    const written = form.restore(text);
    saving = true;
    error = '';
    // What is being read now is older than what is saved
    reading++;
    try {
      await invoke('project_file_write', { target, folder: base, path, text: written, original });
      original = written;
      // The preview shows the draft, so only what the next read is compared with changes here
      return draft === text;
    } catch (e) {
      error = String(e);
      return false;
    } finally {
      saving = false;
      // Asked to go away during a save that left nothing unsaved
      if (!dirty) finishLeaving();
    }
  }

  function finishLeaving() {
    const then = leaving;
    leaving = null;
    then?.();
  }

  async function saveAndLeave() {
    if (await save()) finishLeaving();
  }

  function discard() {
    draft = form.text;
    editorSerial++;
    if (leaving) finishLeaving();
    else void show(true);
  }

  function open(reveal: boolean) {
    invoke('project_file_open', { target, folder: base, path, reveal }).catch((e) => (error = String(e)));
  }

  function handleClick(event: MouseEvent) {
    if (handleCopyClick(event)) return;
    const link = (event.target as Element | null)?.closest?.(`a[${LINK_ATTRIBUTE}]`);
    if (!link) return;
    event.preventDefault();
    const href = link.getAttribute(LINK_ATTRIBUTE) ?? '';
    if (isExternalLink(href)) openUrl(href).catch((e) => console.error('Failed to open link:', e));
  }

  $effect(() => {
    void path;
    void base;
    untrack(() => void show(false));
  });
  let seenRevision = untrack(() => revision);
  $effect(() => {
    if (revision === seenRevision) return;
    seenRevision = revision;
    untrack(refresh);
  });

  onDestroy(() => {
    reading++;
    releaseUrl();
  });

  const small = 'flex shrink-0 items-center gap-1 px-1.5 py-0.5 rounded hover:bg-[#333] text-[#ccc] disabled:opacity-40';
</script>

<div class="flex min-h-0 flex-1 flex-col bg-[#1a1a1a] text-xs text-[#d4d4d4]">
  <div class="flex items-center gap-1 px-2 h-7 shrink-0 border-b border-[#333]">
    <span class="min-w-0 truncate text-white" title={path}>{name}</span>
    <span class="shrink-0 flex-1 text-amber-300" title={dirty ? 'Unsaved edits' : undefined}>{dirty ? '●' : ''}</span>
    {#if preview.kind === 'markdown'}
      {#if editing || dirty}
        <button type="button" class={small} title="Save" disabled={!dirty || saving} onclick={save}><ToolIcon name="save" />{saving ? 'Saving…' : 'Save'}</button>
      {/if}
      <button type="button" class={small} title={editing ? 'Show the preview' : preview.large ? 'Files over 4 MB cannot be edited here' : 'Edit this file'} disabled={preview.large && !editing} aria-pressed={editing} onclick={() => (editing = !editing)} data-annotate="toggle-edit">
        <ToolIcon name={editing ? 'view' : 'edit'} />{editing ? 'Preview' : 'Edit'}
      </button>
    {/if}
    {#if local}
      <button type="button" class={small} title="Open in the default app" onclick={() => open(false)}>Open</button>
      <button type="button" class={small} title="Show in the file manager" onclick={() => open(true)}>Reveal</button>
    {/if}
    <button type="button" class={small} title="Read the file again" aria-label="Refresh the preview" disabled={dirty || saving} onclick={() => show(true)}><ToolIcon name="refresh" /></button>
  </div>
  {#if error}
    <div class="flex items-start gap-2 px-3 py-1 shrink-0 text-red-400">
      <span class="min-w-0 flex-1 whitespace-pre-wrap break-words">{error}</span>
      {#if dirty && !leaving}<button type="button" class={small} onclick={discard}>Discard my edits</button>{/if}
    </div>
  {/if}
  {#if leaving}
    <div class="flex flex-wrap items-center gap-2 px-3 py-1.5 shrink-0 border-b border-amber-700 bg-[#2a1f0a]" role="alertdialog" aria-label="Unsaved edits" data-annotate="unsaved-edits">
      <span class="min-w-0 flex-1">{name} has unsaved edits.</span>
      <button type="button" class="rounded bg-[#3c82dc] px-2 py-0.5 text-[#111] hover:bg-[#5a98e6] disabled:opacity-40" disabled={saving} onclick={saveAndLeave}>Save</button>
      <button type="button" class="rounded bg-[#444] px-2 py-0.5 hover:bg-[#555] disabled:opacity-40" disabled={saving} onclick={discard}>Discard</button>
      <button type="button" class="rounded px-2 py-0.5 hover:bg-[#333]" onclick={() => (leaving = null)}>Keep editing</button>
    </div>
  {/if}

  {#if preview.kind === 'markdown' && editing}
    {#key editorSerial}
      <MarkdownEditor text={draft} onChange={(text) => (draft = text)} onSave={save} />
    {/key}
  {:else}
    <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
    <div class="flex flex-col flex-1 min-h-0 overflow-auto" onclick={handleClick} data-annotate="file-preview">
      {#if preview.kind === 'markdown'}
        <Markdown text={draft} class="px-4 py-3 text-sm" />
      {:else if preview.kind === 'text'}
        <pre class="px-3 py-2 font-mono whitespace-pre-wrap [overflow-wrap:anywhere]">{preview.text}</pre>
      {:else if preview.kind === 'image'}
        <img src={preview.url} alt={name} class="m-auto max-w-full p-3 object-contain" />
      {:else if preview.kind === 'pdf'}
        <iframe src={preview.url} title={name} class="flex-1 w-full border-0"></iframe>
      {:else if preview.kind === 'sheets'}
        {@const sheet = preview.sheets[sheetIndex] ?? preview.sheets[0]}
        {#if preview.sheets.length > 1}
          <div class="flex flex-wrap gap-1 px-2 py-1 shrink-0">
            {#each preview.sheets as { name }, index}
              <button type="button" class="px-2 py-0.5 rounded {index === sheetIndex ? 'bg-[#5a3d14] text-white' : 'text-[#aaa] hover:bg-[#333]'}" onclick={() => (sheetIndex = index)}>{name}</button>
            {/each}
          </div>
        {/if}
        {#if sheet?.truncated}<div class="px-3 py-1 text-amber-300">Only the first part is shown. Open the file to see all of it.</div>{/if}
        {#if sheet && sheet.rows.length > 0}
          <table class="border-collapse self-start">
            <tbody>
              {#each sheet.rows as row, index}
                <tr>
                  <th class="sticky left-0 px-2 bg-[#222] border border-[#333] font-normal text-right text-[#777]">{index + 1}</th>
                  {#each row as cell}<td class="px-2 py-0.5 border border-[#333] max-w-96 truncate" title={cell}>{cell}</td>{/each}
                </tr>
              {/each}
            </tbody>
          </table>
        {:else}
          <div class="px-3 py-2 text-[#888]">The sheet is empty</div>
        {/if}
      {:else if preview.kind === 'none'}
        <div class="px-3 py-2 text-[#888]">{preview.reason}</div>
      {:else}
        <div class="px-3 py-2 text-[#888]">Loading…</div>
      {/if}
    </div>
  {/if}
</div>
