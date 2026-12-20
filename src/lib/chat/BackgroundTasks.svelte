<script lang="ts">
  // 入力欄の下に出す、バックグラウンドで動いているタスクの数 (Claude Code の画面の下の「N background tasks」に倣う)。
  // 押すと一覧を入力欄の上に重ねて開く (欄の高さを変えると、会話の表示がずれるため)
  import { onDestroy, tick } from 'svelte';
  import type { BackgroundTask } from '$ai-chat/types.ts';
  import { backgroundTasksBreakdown, backgroundTasksLabel, formatRunningTime, taskKind } from './background-tasks';

  // onClose は、一覧にフォーカスがあるまま閉じた時にフォーカスを返す先
  let { tasks, onClose }: { tasks: BackgroundTask[]; onClose?: () => void } = $props();

  let open = $state(false);
  let now = $state(Date.now());
  let panel = $state<HTMLDivElement>();

  // 動いている時間は一覧を開いている間だけ出すので、その間だけ刻む
  $effect(() => {
    if (!open) return;
    now = Date.now();
    const timer = setInterval(() => (now = Date.now()), 1000);
    return () => clearInterval(timer);
  });

  // 開いたら一覧にフォーカスを移す。WebKit はボタンを押してもフォーカスを移さないので、そのままだと Esc が
  // 一覧に届かず、入力欄や ChatTab の Esc (応答の中止) に届く。window で拾うと、ほかの画面 (Settings、確認、
  // 検索バー、補完) の Esc まで奪うので、会話の検索バーと同じく、フォーカスが一覧にある時の Esc だけを受ける
  async function toggle() {
    if (open) {
      // 押す前の記録はクリックでだけ使う (押したまま外で離して取り消したクリックの記録を、後の Esc で使わない)
      const hadFocus = focusedBeforePress || listFocused;
      focusedBeforePress = false;
      close(hadFocus);
      return;
    }
    open = true;
    await tick();
    panel?.focus();
  }

  // ボタンを押すと (WebKit では) 一覧のフォーカスは body に落ちるので、押す前に一覧にあったかを覚えておく
  let focusedBeforePress = false;
  // 消える時には activeElement がもう body なので、一覧の focusin / focusout で持つ
  // (要素ごと外れた時は focusout が来ないので、true のまま残る)
  let listFocused = false;

  function close(hadFocus: boolean) {
    listFocused = false;
    open = false;
    // ほかの画面 (ダイアログ、別のタブ) にフォーカスが移っていれば、取り返さない
    if (hadFocus) onClose?.();
  }

  // 最後のタスクが終わって消える時も、一覧にフォーカスがあれば入力欄へ返す
  onDestroy(() => {
    if (open && listFocused) onClose?.();
  });

  function handleKeydown(event: KeyboardEvent) {
    if (!open || event.key !== 'Escape' || event.isComposing) return;
    event.preventDefault();
    event.stopPropagation();
    close(listFocused);
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="relative shrink-0 border-t border-[#333] bg-[#141414] text-[11px]" data-annotate="background-tasks" onkeydown={handleKeydown}>
  {#if open}
    <div bind:this={panel} tabindex="-1" onfocusin={() => (listFocused = true)} onfocusout={(e) => (listFocused = panel?.contains(e.relatedTarget as Node) ?? false)} class="absolute bottom-full left-0 right-0 z-20 max-h-56 overflow-y-auto border-t border-[#444] bg-[#1a1208] shadow-lg focus:outline-none" role="list" aria-label="Background tasks">
      <div class="px-3 py-1 font-semibold text-[#c9a56a]">Background tasks</div>
      {#each tasks as task (task.id)}
        <div class="flex items-center gap-2 px-3 py-1 border-t border-[#333]" role="listitem">
          <span class="bg-dot shrink-0" aria-hidden="true">⏺</span>
          <span class="shrink-0 w-12 text-[#888]">{taskKind(task.type)}</span>
          <span class="flex-1 min-w-0 truncate text-[#ddd]" title={task.description}>{task.description || task.id}</span>
          <span class="shrink-0 font-mono text-[#888]">{formatRunningTime(task.startedAt, now)}</span>
        </div>
      {/each}
    </div>
  {/if}
  <button
    type="button"
    class="flex w-full items-center gap-1.5 px-3 py-0.5 text-left text-[#999] hover:text-[#ddd]"
    title={open ? 'Hide the background tasks' : 'Show the background tasks'}
    aria-expanded={open}
    onpointerdown={() => (focusedBeforePress = listFocused)}
    onclick={toggle}
  >
    <span class="bg-dot" aria-hidden="true">⏺</span>
    <span class="text-[#c9a56a]">{backgroundTasksLabel(tasks)}</span>
    <span class="truncate">· {backgroundTasksBreakdown(tasks)}</span>
    <span class="ms-auto shrink-0 text-[#666]">{open ? '▾ hide' : '▴ show'}</span>
  </button>
</div>

<style>
  .bg-dot {
    color: #c9a56a;
    animation: bg-pulse 1.6s ease-in-out infinite;
  }

  @keyframes bg-pulse {
    0%, 100% {
      opacity: 0.35;
    }
    50% {
      opacity: 1;
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .bg-dot {
      animation: none;
    }
  }
</style>
