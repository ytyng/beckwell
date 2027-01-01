<script lang="ts">
  // The files pane: the files of the projects in a project tab, of the folder the agent works in in any other chat tab.
  // Paths are relative to that folder, or to the projects folder ('' is the list of projects)
  import { onDestroy, untrack } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import { formatAge } from '$lib/chat';
  import { writeClipboard } from '$lib/chat/clipboard';
  import ContextMenu, { type MenuItem } from '$lib/panes/ContextMenu.svelte';
  import ToolIcon from '$lib/panes/ToolIcon.svelte';
  import { LOCAL_TARGET } from '$lib/tab-spec';
  import { breadcrumbs, formatSize, joinPath, rootName, type FileEntry } from './files';

  type Props = {
    // The connection target the files are on
    target: string;
    // The folder to show ('' is the target's default one). null: the projects folder
    base: string | null;
    // The project to show first. The list of projects when there is none
    project: string | null;
    // Changes when files may have changed (a turn ended)
    revision: number;
    // The file in the preview pane
    selected?: string;
    // where: 'auto' depends on the width of the window
    onOpen: (path: string, where: 'auto' | 'pane' | 'window') => void | Promise<void>;
    // The full path comes later. The message waits for it
    onInsert: (path: () => Promise<string>) => void;
    // Takes a full path. A returned text is shown as an error
    onType: (path: string) => string | void | Promise<string | void>;
  };
  let { target, base, project, revision, selected, onOpen, onInsert, onType }: Props = $props();

  const local = $derived(target === LOCAL_TARGET);
  let folder = $state(untrack(() => project) ?? '');
  let entries = $state<FileEntry[]>([]);
  let error = $state('');
  let menu = $state.raw<{ x: number; y: number; items: MenuItem[] } | null>(null);
  // Answers to earlier requests are dropped
  let listing = 0;

  async function list(path: string) {
    const request = ++listing;
    try {
      const found = await invoke<FileEntry[]>('project_files', { target, folder: base, path });
      if (request !== listing) return;
      folder = path;
      entries = found;
      error = '';
    } catch (e) {
      if (request !== listing) return;
      // The project or folder was removed or renamed: go to the top, unless that is what failed
      if (path === folder && path !== '') return list('');
      error = String(e);
    }
  }

  async function withFullPath(path: string, use: (full: string) => unknown) {
    error = '';
    try {
      const problem = await use(await invoke<string>('project_path', { target, folder: base, path }));
      if (typeof problem === 'string') error = problem;
    } catch (e) {
      error = String(e);
    }
  }

  async function open(path: string, where: 'auto' | 'pane' | 'window') {
    error = '';
    try {
      await onOpen(path, where);
    } catch (e) {
      error = String(e);
    }
  }

  function reveal(path: string) {
    invoke('project_file_open', { target, folder: base, path, reveal: true }).catch((e) => (error = String(e)));
  }

  function showMenu(event: MouseEvent, path: string, directory: boolean) {
    event.preventDefault();
    const row = (event.currentTarget as Element).getBoundingClientRect();
    // From the keyboard there is no position
    const at = event.clientX || event.clientY ? { x: event.clientX, y: event.clientY } : { x: row.left + 24, y: row.bottom };
    menu = {
      ...at,
      items: [
        ...(directory ? [] : [
          { label: 'Open in Pane', run: () => open(path, 'pane') },
          { label: 'Open in New Window', run: () => open(path, 'window') },
        ]),
        ...(local ? [{ label: REVEAL_LABEL, run: () => reveal(path) }] : []),
        { label: 'Copy Full Path', run: () => withFullPath(path, writeClipboard) },
        { label: 'Insert Path into Chat', run: () => onInsert(() => invoke<string>('project_path', { target, folder: base, path })) },
        { label: 'Type Path into Terminal', run: () => withFullPath(path, onType) },
      ],
    };
  }

  const REVEAL_LABEL = /Mac/.test(navigator.platform) ? 'Reveal in Finder' : 'Reveal in File Manager';

  $effect(() => {
    void revision;
    untrack(() => void list(folder));
  });

  // The conversation moved on to another project
  $effect(() => {
    const next = project;
    untrack(() => {
      if (next && next !== folder.split('/')[0]) void list(next);
    });
  });

  onDestroy(() => listing++);

  const small = 'flex shrink-0 items-center px-1.5 py-0.5 rounded hover:bg-[#333] text-[#ccc]';
</script>

<div class="flex min-h-0 flex-1 flex-col" data-annotate="file-explorer">
  <div class="flex items-center gap-1 px-2 h-7 shrink-0 border-b border-[#333]">
    <div class="flex flex-1 min-w-0 items-center overflow-hidden whitespace-nowrap">
      {#each breadcrumbs(folder, rootName(base)) as crumb, index (crumb.path)}
        {#if index > 0}<span class="text-[#666]">/</span>{/if}
        <button type="button" class="truncate px-1 py-0.5 rounded hover:bg-[#333] text-[#ccc]" title={index === 0 && base ? base : crumb.name} onclick={() => list(crumb.path)}>{crumb.name}</button>
      {/each}
    </div>
    <button type="button" class={small} title="Read the files again" aria-label="Refresh" onclick={() => list(folder)}><ToolIcon name="refresh" /></button>
  </div>
  {#if error}<div class="px-3 py-1 shrink-0 text-red-400 whitespace-pre-wrap break-words">{error}</div>{/if}
  <div class="flex-1 min-h-0 overflow-y-auto py-1">
    {#each entries as entry (entry.name)}
      {@const path = joinPath(folder, entry.name)}
      <button
        type="button"
        class="flex w-full items-center gap-2 px-2 py-1 text-left hover:bg-[#2a2a2a] {path === selected ? 'bg-[#333]' : ''}"
        onclick={() => (entry.directory ? list(path) : open(path, 'auto'))}
        oncontextmenu={(event) => showMenu(event, path, entry.directory)}
      >
        <span class="flex {entry.directory ? 'text-[#e0b36a]' : 'text-[#888]'}"><ToolIcon name={entry.directory ? 'folder' : 'file'} /></span>
        <span class="flex-1 min-w-0 truncate {entry.directory ? 'text-[#e0b36a]' : 'text-[#ddd]'}" title={entry.name}>{entry.name}{entry.directory ? '/' : ''}</span>
        {#if !entry.directory}<span class="shrink-0 text-[#777]">{formatSize(entry.size)}</span>{/if}
        {#if entry.modified !== null}<span class="shrink-0 w-14 text-right text-[#777]">{formatAge(entry.modified, Date.now() / 1000)}</span>{/if}
      </button>
    {:else}
      {#if !error}<div class="px-3 py-2 text-[#888]">{base === null && folder === '' ? 'No projects yet' : 'No files'}</div>{/if}
    {/each}
  </div>
</div>

{#if menu}<ContextMenu {...menu} onClose={() => (menu = null)} />{/if}
