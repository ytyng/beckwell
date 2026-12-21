<script lang="ts">
  // The list of past sessions to resume. The filter text and the row selected by key are held in here
  import { formatAge } from './index';
  import { filterSessions } from './session-filter';
  import type { SessionSummary } from '$ai-chat/types.ts';
  import type { SavedSessionSummaries } from './session-summaries';

  type Props = {
    sessions: SessionSummary[];
    // Tab names and summaries from chat tabs (per session ID). Shown instead of the record's title when present
    summaries?: SavedSessionSummaries;
    disabled: boolean;
    onResume: (id: string) => void;
    // Esc while the filter field is empty (the parent returns focus to the message input field)
    onLeave: () => void;
  };
  let { sessions, summaries = new Map(), disabled, onResume, onLeave }: Props = $props();

  let query = $state('');
  // The row selected by key. Held by ID, not by row number (if a summary arrives while filtering and adds matches, the same row number points at another session)
  let activeId = $state<string | null>(null);
  // Row number used to stay near the same position when the selected row disappears from the list
  let activeIndex = $state(0);
  let focused = $state(false);
  let lockedHeight = $state<number | null>(null);
  let filterInput = $state<HTMLInputElement>();
  let listElement = $state<HTMLDivElement>();

  const filtering = $derived(query.trim() !== '');
  const matches = $derived(filterSessions(sessions, query, summaries));
  // If the selected row disappears (e.g. the list was reloaded and has fewer rows), point at the same position or the last row
  const current = $derived.by(() => {
    const index = activeId === null ? -1 : matches.findIndex((match) => match.session.id === activeId);
    return index !== -1 ? index : Math.min(activeIndex, matches.length - 1);
  });

  export function focusFilter() {
    filterInput?.focus();
  }

  function setQuery(value: string) {
    // When rows drop out and the list shrinks, the field being typed in moves on screen, along with the conversation scrolled to the bottom.
    // While filtering, keep the height from before filtering
    if (!value.trim()) lockedHeight = null;
    else if (!filtering) lockedHeight = listElement?.offsetHeight ?? null;
    query = value;
    // Also pin the selected first row by ID when Enter is pressed without using the arrow keys
    activeId = filterSessions(sessions, value, summaries)[0]?.session.id ?? null;
    activeIndex = 0;
    if (listElement) listElement.scrollTop = 0;
  }

  // Bring the selected row into the visible part of the list. Enter starts the selected row, so do not leave a hidden row selected.
  // scrollIntoView also scrolls the outer conversation, so it is not used
  function reveal(index: number) {
    const row = listElement?.querySelector<HTMLElement>(`[data-index="${index}"]`);
    if (!listElement || !row) return;
    const box = listElement.getBoundingClientRect();
    const rect = row.getBoundingClientRect();
    if (rect.top < box.top) listElement.scrollTop -= box.top - rect.top;
    else if (rect.bottom > box.bottom) listElement.scrollTop += rect.bottom - box.bottom;
  }

  function move(delta: number) {
    if (matches.length === 0) return;
    activeIndex = Math.max(0, Math.min(matches.length - 1, current + delta));
    activeId = matches[activeIndex].session.id;
    reveal(activeIndex);
  }

  // When entering the field after scrolling the list, the selected row (the first one) is not visible
  function handleFocus() {
    focused = true;
    reveal(current);
  }

  function handleKeydown(event: KeyboardEvent) {
    // Do nothing on the Enter that confirms an IME conversion or the Esc that cancels one
    if (event.isComposing || event.keyCode === 229) return;
    if (event.metaKey || event.ctrlKey || event.altKey) return;
    if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
      event.preventDefault();
      move(event.key === 'ArrowDown' ? 1 : -1);
    } else if (event.key === 'Enter') {
      event.preventDefault();
      const match = matches[current];
      if (match && !disabled) onResume(match.session.id);
    } else if (event.key === 'Escape') {
      // Do not pass it to the chat tab's Esc (close search, stop the reply)
      event.preventDefault();
      event.stopPropagation();
      if (query) setQuery('');
      else onLeave();
    }
  }
</script>

<div class="rounded border border-[#3a3a3a] bg-[#1a1a1a] text-xs" data-annotate="past-sessions" data-find-ignore>
  <div class="flex items-center gap-3 px-3 py-1.5 border-b border-[#333] text-[#999]">
    <span class="shrink-0">Resume a previous session</span>
    <input
      bind:this={filterInput}
      type="text"
      class="flex-1 min-w-0 rounded border border-[#333] bg-[#141414] px-2 py-0.5 text-[#ddd] placeholder:text-[#666] focus:outline-none focus:border-[#666]"
      placeholder="Filter by title or session ID"
      aria-label="Filter sessions"
      spellcheck="false"
      autocomplete="off"
      autocapitalize="off"
      value={query}
      oninput={(event) => setQuery(event.currentTarget.value)}
      onkeydown={handleKeydown}
      onfocus={handleFocus}
      onblur={() => (focused = false)}
    />
    {#if filtering}
      <span class="shrink-0 font-mono {matches.length === 0 ? 'text-red-400' : ''}" data-annotate="past-sessions-count">{matches.length}/{sessions.length}</span>
    {/if}
  </div>
  <div bind:this={listElement} class="max-h-72 overflow-y-auto" style:min-height={lockedHeight === null ? undefined : `${lockedHeight}px`}>
    {#each matches as { session, byId }, index (session.id)}
      {@const saved = summaries.get(session.id)}
      {@const title = saved?.title || session.title}
      <!-- Show the row selected by key only while the filter field has focus (so the list shown at startup does not look like its first row is selected) -->
      <button
        type="button"
        class="flex w-full items-start gap-3 px-3 py-1.5 text-left hover:bg-[#2a2a2a] disabled:opacity-40 {focused && index === current ? 'bg-[#2a2a2a]' : ''}"
        data-index={index}
        aria-current={focused && index === current ? 'true' : undefined}
        {disabled}
        onclick={() => onResume(session.id)}
      >
        <span class="flex-1 min-w-0">
          <!-- When a tab name is shown, show the record's title (the last instruction etc.) on hover -->
          <span class="block truncate {title ? '' : 'text-[#777]'}" data-annotate="past-session-title" title={saved?.title && session.title ? session.title : undefined}>{title || '(untitled)'}</span>
          {#if saved?.summary}
            <span class="block line-clamp-2 wrap-anywhere text-[11px] leading-4 text-[#8a8a8a]" data-annotate="past-session-summary">{saved.summary}</span>
          {/if}
        </span>
        {#if session.updatedAt !== null}
          <span class="shrink-0 text-[#888]">{formatAge(session.updatedAt, Date.now() / 1000)}</span>
        {/if}
        <span class="shrink-0 font-mono {byId ? 'text-[#c9a56a]' : 'text-[#666]'}" title={session.id}>{session.id.slice(0, 8)}</span>
      </button>
    {:else}
      <div class="px-3 py-1.5 text-[#777]">No matching sessions</div>
    {/each}
  </div>
</div>
