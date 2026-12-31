<script lang="ts">
  // The files of the projects, beside the conversation of a project tab. Paths are relative to the projects folder ('' is the list of projects)
  import { onDestroy, untrack } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import { openUrl } from '@tauri-apps/plugin-opener';
  import { handleCopyClick } from '$ai-chat/copy.ts';
  import { isExternalLink, LINK_ATTRIBUTE } from '$ai-chat/markdown.ts';
  import { formatAge } from '$lib/chat';
  import { LOCAL_TARGET } from '$lib/tab-spec';
  import Markdown from '$lib/chat/Markdown.svelte';
  import { breadcrumbs, decodeText, formatSize, imageType, joinPath, previewKind, type FileEntry } from './files';
  import { readCsv, readXlsx, type Sheet } from './xlsx';

  type Props = {
    // The connection target the projects are on
    target: string;
    // The project to show first. The list of projects when there is none
    project: string | null;
    // Changes when files may have changed (a turn ended)
    revision: number;
    onClose: () => void;
  };
  let { target, project, revision, onClose }: Props = $props();

  type Preview =
    | { kind: 'loading' }
    | { kind: 'markdown' | 'text'; text: string }
    | { kind: 'image' | 'pdf'; url: string }
    | { kind: 'sheets'; sheets: Sheet[] }
    | { kind: 'none'; reason: string };

  const local = $derived(target === LOCAL_TARGET);
  let folder = $state(untrack(() => project) ?? '');
  let entries = $state<FileEntry[]>([]);
  let error = $state('');
  let file = $state<string | null>(null);
  let preview = $state<Preview>({ kind: 'loading' });
  let sheetIndex = $state(0);
  // Answers to earlier requests are dropped
  let listing = 0;
  let reading = 0;
  let objectUrl: string | null = null;

  function releaseUrl() {
    if (objectUrl) URL.revokeObjectURL(objectUrl);
    objectUrl = null;
  }

  async function list(path: string) {
    const request = ++listing;
    try {
      const found = await invoke<FileEntry[]>('project_files', { target, path });
      if (request !== listing) return;
      folder = path;
      entries = found;
      error = '';
    } catch (e) {
      if (request !== listing) return;
      // The project was removed or renamed: go to the list, unless that is what failed
      if (path === folder && path !== '') return list('');
      error = String(e);
    }
  }

  async function load(path: string): Promise<Preview> {
    const kind = previewKind(path);
    if (kind === 'none') return { kind: 'none', reason: 'This kind of file has no preview' };
    const bytes = new Uint8Array(await invoke<ArrayBuffer>('project_file_read', { target, path }));
    // The type is given here, never taken from the file, so that nothing is shown as a web page
    if (kind === 'image' || kind === 'pdf') {
      return { kind, url: URL.createObjectURL(new Blob([bytes], { type: kind === 'pdf' ? 'application/pdf' : imageType(path) })) };
    }
    if (kind === 'xlsx') return { kind: 'sheets', sheets: await readXlsx(bytes) };
    const text = decodeText(bytes);
    if (text === null) return { kind: 'none', reason: 'This file is not text' };
    if (kind === 'csv' || kind === 'tsv') return { kind: 'sheets', sheets: [readCsv(text, kind === 'csv' ? ',' : '\t')] };
    return { kind: kind === 'markdown' ? 'markdown' : 'text', text };
  }

  async function show(path: string, keep = false) {
    const request = ++reading;
    file = path;
    if (!keep) {
      preview = { kind: 'loading' };
      sheetIndex = 0;
    }
    const next = await load(path).catch((e): Preview => ({ kind: 'none', reason: e instanceof Error ? e.message : String(e) }));
    const url = 'url' in next ? next.url : null;
    if (request !== reading) {
      if (url) URL.revokeObjectURL(url);
      return;
    }
    releaseUrl();
    objectUrl = url;
    preview = next;
  }

  function closeFile() {
    reading++;
    file = null;
    releaseUrl();
  }

  function refresh() {
    void list(folder);
    // Reloading a PDF would go back to its first page
    if (file && preview.kind !== 'pdf') void show(file, true);
  }

  function open(reveal: boolean) {
    const path = file ?? folder;
    invoke('project_file_open', { target, path, reveal }).catch((e) => (error = String(e)));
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
    void revision;
    untrack(refresh);
  });

  // The conversation moved on to another project
  $effect(() => {
    const next = project;
    untrack(() => {
      if (next && next !== folder.split('/')[0]) {
        closeFile();
        void list(next);
      }
    });
  });

  onDestroy(() => {
    listing++;
    reading++;
    releaseUrl();
  });

  const small = 'shrink-0 px-1.5 py-0.5 rounded hover:bg-[#333] text-[#ccc] disabled:opacity-40';
</script>

<div class="flex flex-col w-1/2 min-w-0 shrink-0 border-l border-[#444] bg-[#1a1a1a] text-xs" data-annotate="file-explorer">
  <div class="flex items-center gap-1 px-2 h-8 shrink-0 border-b border-[#333]">
    <div class="flex flex-1 min-w-0 items-center overflow-hidden whitespace-nowrap">
      {#each breadcrumbs(folder) as crumb, index (crumb.path)}
        {#if index > 0}<span class="text-[#666]">/</span>{/if}
        <button
          type="button"
          class="truncate px-1 py-0.5 rounded hover:bg-[#333] text-[#ccc]"
          onclick={() => {
            closeFile();
            void list(crumb.path);
          }}>{crumb.name}</button>
      {/each}
      {#if file}<span class="text-[#666]">/</span><span class="truncate px-1 text-white">{file.split('/').at(-1)}</span>{/if}
    </div>
    {#if file && local}
      <button type="button" class={small} title="Open in the default app" onclick={() => open(false)}>Open</button>
    {/if}
    {#if local}
      <button type="button" class={small} title="Show in the file manager" onclick={() => open(true)}>Reveal</button>
    {/if}
    <button type="button" class={small} title="Read the files again" aria-label="Refresh" onclick={refresh}>↻</button>
    <button type="button" class={small} title="Close the files" aria-label="Close the files" onclick={onClose}>✕</button>
  </div>
  {#if error}<div class="px-3 py-1 shrink-0 text-red-400 whitespace-pre-wrap break-words">{error}</div>{/if}

  {#if file}
    <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
    <div class="flex flex-col flex-1 min-h-0 overflow-auto" onclick={handleClick} data-annotate="file-preview">
      {#if preview.kind === 'markdown'}
        <Markdown text={preview.text} class="px-4 py-3 text-sm" />
      {:else if preview.kind === 'text'}
        <pre class="px-3 py-2 font-mono whitespace-pre-wrap [overflow-wrap:anywhere]">{preview.text}</pre>
      {:else if preview.kind === 'image'}
        <img src={preview.url} alt={file} class="m-auto max-w-full p-3 object-contain" />
      {:else if preview.kind === 'pdf'}
        <iframe src={preview.url} title={file} class="flex-1 w-full border-0"></iframe>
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
  {:else}
    <div class="flex-1 min-h-0 overflow-y-auto py-1">
      {#each entries as entry (entry.name)}
        <button
          type="button"
          class="flex w-full items-center gap-3 px-3 py-1 text-left hover:bg-[#2a2a2a]"
          onclick={() => (entry.directory ? list(joinPath(folder, entry.name)) : show(joinPath(folder, entry.name)))}
        >
          <span class="flex-1 min-w-0 truncate {entry.directory ? 'text-[#e0b36a]' : 'text-[#ddd]'}">{entry.name}{entry.directory ? '/' : ''}</span>
          {#if !entry.directory}<span class="shrink-0 text-[#777]">{formatSize(entry.size)}</span>{/if}
          {#if entry.modified !== null}<span class="shrink-0 w-16 text-right text-[#777]">{formatAge(entry.modified, Date.now() / 1000)}</span>{/if}
        </button>
      {:else}
        {#if !error}<div class="px-3 py-2 text-[#888]">{folder === '' ? 'No projects yet' : 'No files'}</div>{/if}
      {/each}
    </div>
  {/if}
</div>
