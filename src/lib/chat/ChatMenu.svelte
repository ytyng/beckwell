<script lang="ts">
  // チャットタブのヘッダー右端 (活動の印の左) の ⋮ メニュー。
  // 要約バーの表示の切り替え、モデルの切り替え、Restart を入れる (ヘッダーに並べていた
  // モデルの選択欄と Restart のボタンはここへ移した。ヘッダーが埋まって cwd 欄が縮むため)。
  // 状態は親のものなので、ここでは書き換えずにコールバックで頼む
  import type { ModelChoice } from '$ai-chat/types.ts';

  type Props = {
    // エージェントが選べるモデル。空ならモデルの項目は出さない (Codex)
    models: ModelChoice[];
    // 選んでいるモデル。空は既定のモデル。一覧に無い値でも、選んでいるものとして出す (次の起動で --model に渡る)
    model: string;
    onModelChange: (model: string) => void;
    modelDisabled?: boolean;
    // 要約バー (タブバーの下の欄) を出しているか。summaryAvailable が false (config.yaml の tabSummary が無効) なら
    // 項目は出すが押せない (何を有効にすれば使えるかが分かるように)
    summaryBar: boolean;
    summaryAvailable: boolean;
    onToggleSummaryBar: () => void;
    // Restart / Start の項目。showRestart が false の時 (永続セッションに繋ぎ直せる間) は出さない
    showRestart: boolean;
    restartLabel: string;
    restartTitle?: string;
    restartDisabled?: boolean;
    onRestart: () => void;
  };
  let {
    models,
    model,
    onModelChange,
    modelDisabled = false,
    summaryBar,
    summaryAvailable,
    onToggleSummaryBar,
    showRestart,
    restartLabel,
    restartTitle,
    restartDisabled = false,
    onRestart,
  }: Props = $props();

  let open = $state(false);
  let root = $state<HTMLElement | null>(null);
  let trigger = $state<HTMLButtonElement | null>(null);
  let panel = $state<HTMLElement | null>(null);
  const unlistedModel = $derived(model !== '' && !models.some((choice) => choice.value === model));

  // 押せる項目 (キーで移る先)
  function enabledItems(): HTMLButtonElement[] {
    return Array.from(panel?.querySelectorAll<HTMLButtonElement>('button:not(:disabled)') ?? []);
  }

  // 開いたら最初の項目にフォーカスを移す (ネイティブの select と同じく、キーだけで選べるように)
  $effect(() => {
    if (open) enabledItems()[0]?.focus();
  });

  // 閉じる。キーで閉じた時と項目を選んだ時は ⋮ のボタンへフォーカスを戻す (項目が消えてフォーカスが body に落ちないように)。
  // 外を押して閉じた時は戻さない (押した先へ移るのを邪魔しない)
  function close(restoreFocus: boolean) {
    open = false;
    if (restoreFocus) trigger?.focus();
  }

  // 項目を選んだら閉じる。切り替えの要求は親に頼む (ここでは状態を持たない)
  function choose(action: () => void) {
    close(true);
    action();
  }

  // メニューの外を押したら閉じる (mousedown で見る。click だと、外のボタンが押されてから閉じる)
  function onWindowMouseDown(event: MouseEvent) {
    if (open && root && !root.contains(event.target as Node)) close(false);
  }

  function onWindowKeyDown(event: KeyboardEvent) {
    if (open && event.key === 'Escape') {
      event.preventDefault();
      close(true);
    }
  }

  // 上下の矢印 (と Home / End) で項目を移る。端で折り返す
  function onPanelKeyDown(event: KeyboardEvent) {
    const items = enabledItems();
    if (items.length === 0) return;
    const index = items.indexOf(document.activeElement as HTMLButtonElement);
    let next: number;
    if (event.key === 'ArrowDown') next = (index + 1) % items.length;
    else if (event.key === 'ArrowUp') next = (index - 1 + items.length) % items.length;
    else if (event.key === 'Home') next = 0;
    else if (event.key === 'End') next = items.length - 1;
    else return;
    event.preventDefault();
    items[next].focus();
  }

  // Tab などでフォーカスがメニューの外へ出たら閉じる (開いたまま裏に残さない)
  function onFocusOut(event: FocusEvent) {
    if (open && root && !(event.relatedTarget instanceof Node && root.contains(event.relatedTarget))) open = false;
  }

  const itemClass = 'flex items-center gap-2 w-full px-3 py-1.5 text-left text-[#ddd] hover:bg-[#333] disabled:opacity-40 disabled:hover:bg-transparent';
</script>

<svelte:window onmousedown={onWindowMouseDown} onkeydown={onWindowKeyDown} />

<div class="relative shrink-0" bind:this={root} onfocusout={onFocusOut} data-annotate="chat-menu">
  <button
    type="button"
    bind:this={trigger}
    class="flex items-center justify-center w-7 h-7 rounded text-base leading-none {open ? 'bg-[#4a4a4a] text-white' : 'bg-[#333] hover:bg-[#444] text-[#ccc]'}"
    title="More actions"
    aria-label="More actions"
    aria-haspopup="menu"
    aria-expanded={open}
    onclick={() => (open ? close(false) : (open = true))}
  >⋮</button>
  {#if open}
    <div
      class="absolute right-0 top-full mt-1 z-30 min-w-48 py-1 rounded border border-[#444] bg-[#1e1e1e] shadow-lg shadow-black/50 text-xs whitespace-nowrap"
      role="menu"
      tabindex="-1"
      bind:this={panel}
      onkeydown={onPanelKeyDown}
    >
      <button
        type="button"
        class={itemClass}
        role="menuitemcheckbox"
        aria-checked={summaryBar}
        disabled={!summaryAvailable}
        title={summaryAvailable
          ? 'Show the tab summary in a line under the tab bar (for this run only; config.yaml is not changed)'
          : 'Enable tabSummary in config.yaml to use the summaries'}
        onclick={() => choose(onToggleSummaryBar)}
      >
        <span class="shrink-0 w-4 text-center" aria-hidden="true">{summaryBar ? '✓' : ''}</span>
        <span>Show summary bar</span>
      </button>
      {#if models.length > 0}
        <div class="my-1 border-t border-[#333]" role="separator"></div>
        <div class="px-3 py-1 text-[#777]">Model</div>
        {#each [{ value: '', label: 'default model' }, ...models] as choice (choice.value)}
          <button
            type="button"
            class={itemClass}
            role="menuitemradio"
            aria-checked={model === choice.value}
            disabled={modelDisabled}
            onclick={() => choose(() => onModelChange(choice.value))}
          >
            <span class="shrink-0 w-4 text-center" aria-hidden="true">{model === choice.value ? '✓' : ''}</span>
            <span>{choice.label}</span>
          </button>
        {/each}
        {#if unlistedModel}
          <!-- 一覧に無いモデルを選んでいる時 (別のタブから移してきた等)。選んでいることが見えるように出す -->
          <button type="button" class={itemClass} role="menuitemradio" aria-checked="true" disabled={modelDisabled} onclick={() => close(true)}>
            <span class="shrink-0 w-4 text-center" aria-hidden="true">✓</span>
            <span>{model}</span>
          </button>
        {/if}
      {/if}
      {#if showRestart}
        <div class="my-1 border-t border-[#333]" role="separator"></div>
        <button type="button" class={itemClass} role="menuitem" disabled={restartDisabled} title={restartTitle} onclick={() => choose(onRestart)}>
          <span class="shrink-0 w-4" aria-hidden="true"></span>
          <span>{restartLabel}</span>
        </button>
      {/if}
    </div>
  {/if}
</div>
