<script lang="ts">
  // 続きから始める過去のセッションの一覧。絞り込みの文字と、キーで選んでいる行はこの中に持つ
  import { formatAge } from './index';
  import { filterSessions } from './session-filter';
  import type { SessionSummary } from '$ai-chat/types.ts';
  import type { SavedSessionSummaries } from './session-summaries';

  type Props = {
    sessions: SessionSummary[];
    // チャットタブで付いたタブ名と要約 (セッション ID ごと)。あれば記録の題の代わりに出す
    summaries?: SavedSessionSummaries;
    disabled: boolean;
    onResume: (id: string) => void;
    // 絞り込みの欄が空の時の Esc (親がメッセージの入力欄へフォーカスを戻す)
    onLeave: () => void;
  };
  let { sessions, summaries = new Map(), disabled, onResume, onLeave }: Props = $props();

  let query = $state('');
  // キーで選んでいる行。行番号ではなく ID で持つ (絞り込み中に要約が届いて一致が増えると、同じ行番号が別のセッションを指す)
  let activeId = $state<string | null>(null);
  // 選んでいた行が一覧から消えた時に、近い位置に残すための行番号
  let activeIndex = $state(0);
  let focused = $state(false);
  let lockedHeight = $state<number | null>(null);
  let filterInput = $state<HTMLInputElement>();
  let listElement = $state<HTMLDivElement>();

  const filtering = $derived(query.trim() !== '');
  const matches = $derived(filterSessions(sessions, query, summaries));
  // 選んでいた行が消えたら (一覧が読み直されて行が減った時など)、同じ位置か末尾の行を指す
  const current = $derived.by(() => {
    const index = activeId === null ? -1 : matches.findIndex((match) => match.session.id === activeId);
    return index !== -1 ? index : Math.min(activeIndex, matches.length - 1);
  });

  export function focusFilter() {
    filterInput?.focus();
  }

  function setQuery(value: string) {
    // 行が減って一覧が縮むと、末尾まで送ってある会話ごと、打っている欄が画面の中で動く。
    // 絞り込んでいる間は、絞り込む前の高さを保つ
    if (!value.trim()) lockedHeight = null;
    else if (!filtering) lockedHeight = listElement?.offsetHeight ?? null;
    query = value;
    // 矢印キーを押さずに Enter を押す時も、選んでいる先頭の行を ID で押さえる
    activeId = filterSessions(sessions, value, summaries)[0]?.session.id ?? null;
    activeIndex = 0;
    if (listElement) listElement.scrollTop = 0;
  }

  // 選んでいる行を一覧の見える範囲に入れる。Enter で始まるのは選んでいる行なので、見えていない行を選んだままにしない。
  // scrollIntoView は外側の会話まで動かすので使わない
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

  // 一覧をスクロールしてから欄に入った時、選んでいる行 (先頭) は見えていない
  function handleFocus() {
    focused = true;
    reveal(current);
  }

  function handleKeydown(event: KeyboardEvent) {
    // IME の変換を確定する Enter や、取り消す Esc では動かない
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
      // チャットタブの Esc (検索を閉じる、応答を止める) に渡さない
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
      <!-- キーで選んでいる行は、絞り込みの欄にフォーカスがある間だけ見せる (起動時に出る一覧で、先頭が選ばれて見えないように) -->
      <button
        type="button"
        class="flex w-full items-start gap-3 px-3 py-1.5 text-left hover:bg-[#2a2a2a] disabled:opacity-40 {focused && index === current ? 'bg-[#2a2a2a]' : ''}"
        data-index={index}
        aria-current={focused && index === current ? 'true' : undefined}
        {disabled}
        onclick={() => onResume(session.id)}
      >
        <span class="flex-1 min-w-0">
          <!-- タブ名を出している時は、記録の題 (最後の指示など) をホバーで見せる -->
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
