<script lang="ts">
  // The projects and past sessions to go on with, in a project tab. Shows who worked on each: Claude or Codex
  import type { SessionSummary } from '$ai-chat/types.ts';
  import { formatAge } from '$lib/chat';
  import type { SavedSessionSummaries } from '$lib/chat/session-summaries';
  import { AGENT_LABELS, type ChatAgent } from '$lib/tab-spec';
  import { filterRows, projectRows, type ProjectEntry, type ProjectRow, type RowSession } from './project-list';

  type Props = {
    projects: ProjectEntry[];
    sessions: SessionSummary[];
    summaries?: SavedSessionSummaries;
    // The agent of this tab
    agent: ChatAgent;
    disabled: boolean;
    // project: null for a session outside the projects
    onResume: (session: RowSession, project: string | null) => void;
    // A project without a session to resume
    onContinue: (project: string, title: string) => void;
    // Esc in the empty filter field
    onLeave: () => void;
  };
  let { projects, sessions, summaries = new Map(), agent, disabled, onResume, onContinue, onLeave }: Props = $props();

  const MAX_SESSIONS = 4;
  const BADGE: Record<ChatAgent, string> = { claude: 'bg-[#6b3a22]', codex: 'bg-[#23506b]', opencode: 'bg-[#444]' };

  let query = $state('');
  let currentKey = $state<string | null>(null);
  // Used to stay near the same place when the current row disappears
  let currentIndex = $state(0);
  let focused = $state(false);
  // While filtering, the list keeps its height, so that the field does not move on the screen
  let lockedHeight = $state<number | null>(null);
  let filterInput = $state<HTMLInputElement>();
  let list = $state<HTMLDivElement>();
  const rows = $derived(projectRows(projects, sessions, summaries, agent));
  const matches = $derived(filterRows(rows, query));
  const current = $derived.by(() => {
    const index = matches.findIndex(({ key }) => key === currentKey);
    return index !== -1 ? index : Math.max(0, Math.min(currentIndex, matches.length - 1));
  });

  export function focusFilter() {
    filterInput?.focus();
  }

  function setQuery(value: string) {
    if (!value.trim()) lockedHeight = null;
    else lockedHeight ??= list?.offsetHeight ?? null;
    query = value;
    // By its key, so that Enter opens the row that was seen, even if more projects or sessions arrive
    currentKey = filterRows(rows, value)[0]?.key ?? null;
    currentIndex = 0;
    if (list) list.scrollTop = 0;
  }

  // Enter opens the current row, so it must not be out of sight. scrollIntoView would move the conversation around it too
  function reveal(index: number) {
    const row = list?.children[index] as HTMLElement | undefined;
    if (!list || !row) return;
    if (row.offsetTop < list.scrollTop) list.scrollTop = row.offsetTop;
    else if (row.offsetTop + row.offsetHeight > list.scrollTop + list.clientHeight) list.scrollTop = row.offsetTop + row.offsetHeight - list.clientHeight;
  }

  function open(row: ProjectRow) {
    if (disabled) return;
    if (row.sessions.length > 0) onResume(row.sessions[0], row.project);
    else if (row.project) onContinue(row.project, row.title);
  }

  function agentsOf(row: ProjectRow): ChatAgent[] {
    return [...new Set(row.sessions.map(({ agent }) => agent))];
  }

  function handleKeydown(event: KeyboardEvent) {
    // The Enter and Esc of an IME conversion are not ours
    if (event.isComposing || event.keyCode === 229 || event.metaKey || event.ctrlKey || event.altKey) return;
    if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
      event.preventDefault();
      const index = Math.max(0, Math.min(matches.length - 1, current + (event.key === 'ArrowDown' ? 1 : -1)));
      currentKey = matches[index]?.key ?? null;
      currentIndex = index;
      reveal(index);
    } else if (event.key === 'Enter') {
      event.preventDefault();
      const row = matches[current];
      if (row) open(row);
    } else if (event.key === 'Escape') {
      event.preventDefault();
      event.stopPropagation();
      if (query) setQuery('');
      else onLeave();
    }
  }
</script>

{#snippet badge(name: ChatAgent)}
  <span class="shrink-0 rounded px-1 text-[10px] leading-4 text-white {BADGE[name]}">{AGENT_LABELS[name]}</span>
{/snippet}

<div class="rounded border border-[#3a3a3a] bg-[#1a1a1a] text-xs" data-annotate="project-picker" data-find-ignore>
  <div class="flex items-center gap-3 px-3 py-1.5 border-b border-[#333] text-[#999]">
    <span class="shrink-0">Continue a project</span>
    <input
      bind:this={filterInput}
      value={query}
      type="text"
      class="flex-1 min-w-0 rounded border border-[#333] bg-[#141414] px-2 py-0.5 text-[#ddd] placeholder:text-[#666] focus:outline-none focus:border-[#666]"
      placeholder="Filter by title or session ID"
      aria-label="Filter projects"
      spellcheck="false"
      autocomplete="off"
      autocapitalize="off"
      oninput={(event) => setQuery(event.currentTarget.value)}
      onkeydown={handleKeydown}
      onfocus={() => {
        focused = true;
        reveal(current);
      }}
      onblur={() => (focused = false)}
    />
    {#if query.trim()}<span class="shrink-0 font-mono {matches.length === 0 ? 'text-red-400' : ''}">{matches.length}/{rows.length}</span>{/if}
  </div>
  <div bind:this={list} class="relative max-h-96 overflow-y-auto" style:min-height={lockedHeight === null ? undefined : `${lockedHeight}px`}>
    {#each matches as row, index (row.key)}
      <div class="hover:bg-[#2a2a2a] {focused && index === current ? 'bg-[#2a2a2a]' : ''}" data-row>
        <button type="button" class="flex w-full items-start gap-2 px-3 py-1.5 text-left disabled:opacity-40" aria-current={focused && index === current ? 'true' : undefined} {disabled} onclick={() => open(row)}>
          <span class="flex-1 min-w-0">
            <span class="block truncate {row.title ? '' : 'text-[#777]'} {row.done ? 'text-[#999]' : ''}" title={row.project ?? undefined}>{row.title || '(untitled)'}</span>
            {#if row.summary}<span class="block line-clamp-2 wrap-anywhere text-[11px] leading-4 text-[#8a8a8a]">{row.summary}</span>{/if}
          </span>
          {#if row.project === null}<span class="shrink-0 text-[#777]" title="This session is not recorded in a project">session</span>{/if}
          {#if row.done}<span class="shrink-0 text-[#6a9a6a]">done</span>{/if}
          {#each agentsOf(row) as name (name)}{@render badge(name)}{/each}
          {#if row.updatedAt !== null}<span class="shrink-0 w-14 text-right text-[#888]">{formatAge(row.updatedAt, Date.now() / 1000)}</span>{/if}
        </button>
        {#if row.sessions.length > 1}
          <div class="flex flex-wrap items-center gap-1 px-3 pb-1.5 text-[11px] text-[#777]">
            <span>Sessions:</span>
            {#each row.sessions.slice(0, MAX_SESSIONS) as session (session.sessionId)}
              <button
                type="button"
                class="flex max-w-56 items-center gap-1 rounded border border-[#333] px-1 text-[#aaa] hover:bg-[#3a3a3a] disabled:opacity-40"
                title={`Resume ${AGENT_LABELS[session.agent]} session ${session.sessionId}`}
                {disabled}
                onclick={() => onResume(session, row.project)}
              >{@render badge(session.agent)}<span class="truncate">{session.title || session.sessionId.slice(0, 8)}</span></button>
            {/each}
            {#if row.sessions.length > MAX_SESSIONS}<span>+{row.sessions.length - MAX_SESSIONS}</span>{/if}
          </div>
        {/if}
      </div>
    {:else}
      <div class="px-3 py-1.5 text-[#777]">No matching projects</div>
    {/each}
  </div>
</div>
