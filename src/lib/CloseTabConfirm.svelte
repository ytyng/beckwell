<script lang="ts">
  // 書きかけの文字が残っているチャットタブを閉じる前の確認。
  // 誤って押した Cmd+W の続きで打ったキーで閉じてしまわないよう、最初のフォーカスは Cancel に置く
  // (そのまま打ち続けた Enter は「閉じない」になる)。フォーカスを自分に移すのは、チャットタブの Esc
  // (応答の中止) や Cmd+F が、タブの外にフォーカスがあるキーを無視するため (SettingsModal と同じ)
  import { onMount } from 'svelte';

  type Props = {
    // 閉じるタブの名前と接続先 (下書きはその接続先ごとに残す)
    title: string;
    target: string;
    // 下書きを記録に書けなかった (閉じると、アプリを終了した時に失われる)
    unsaved?: boolean;
    onConfirm: () => void;
    onCancel: () => void;
  };

  let { title, target, unsaved = false, onConfirm, onCancel }: Props = $props();

  let dialog = $state<HTMLDivElement | null>(null);

  let cancelButton = $state<HTMLButtonElement | null>(null);
  let confirmButton = $state<HTMLButtonElement | null>(null);

  onMount(() => {
    cancelButton?.focus();
  });

  function handleKeydown(event: KeyboardEvent) {
    if (event.key === 'Escape') {
      event.preventDefault();
      event.stopPropagation();
      onCancel();
    } else if (event.key === 'Tab') {
      // フォーカスを 2 つのボタンの間に閉じ込める
      event.preventDefault();
      (document.activeElement === cancelButton ? confirmButton : cancelButton)?.focus();
    }
  }

  // 確認を出している間に、後ろの入力欄がフォーカスを取ることがある (エージェントの起動や画像の取り込みが終わった時に
  // ChatTab が入力欄へフォーカスする)。そのままだと、確認の後ろで文字を打ったり送ったりできてしまうので戻す
  function handleFocusIn(event: FocusEvent) {
    if (event.target instanceof Node && dialog && !dialog.contains(event.target)) cancelButton?.focus();
  }

  const button = 'rounded border px-3 py-1 text-xs outline-none focus-visible:ring-2 focus-visible:ring-[#e0b36a]';
</script>

<svelte:window onkeydowncapture={handleKeydown} onfocusincapture={handleFocusIn} />

<div
  class="fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4"
  role="presentation"
  data-modal
  data-annotate="backdrop-close-tab"
  onclick={(e) => {
    if (e.target === e.currentTarget) onCancel();
  }}
>
  <div
    class="flex w-full max-w-md flex-col gap-3 rounded-lg border border-[#3a3a3a] bg-[#1c1c1c] p-4 text-[#d4d4d4] shadow-xl"
    role="alertdialog"
    aria-modal="true"
    aria-labelledby="close-tab-title"
    aria-describedby="close-tab-text"
    bind:this={dialog}
  >
    <div id="close-tab-title" class="text-sm font-semibold">Close “{title}”?</div>
    {#if unsaved}
      <p id="close-tab-text" class="text-xs text-[#f87171]" data-annotate="text-close-tab-unsaved">
        The message you were typing could not be saved, so it will be lost when Beckwell quits. Cancel and copy it first
        if you need it.
      </p>
    {:else}
      <p id="close-tab-text" class="text-xs text-[#a3a3a3]">
        The message you were typing has not been sent. It will be kept, and put back in the next chat tab you open for
        <span class="font-mono text-[#d4d4d4]">{target}</span>.
      </p>
    {/if}
    <div class="flex justify-end gap-2">
      <button
        type="button"
        class={`${button} border-[#4a4a4a] text-[#d4d4d4] hover:bg-[#2a2a2a]`}
        data-annotate="button-close-tab-cancel"
        bind:this={cancelButton}
        onclick={onCancel}
      >
        Cancel
      </button>
      <button
        type="button"
        class={`${button} border-[#7f1d1d] bg-[#7f1d1d]/40 text-[#fecaca] hover:bg-[#7f1d1d]/70`}
        data-annotate="button-close-tab-confirm"
        bind:this={confirmButton}
        onclick={onConfirm}
      >
        {unsaved ? 'Close Anyway' : 'Close Tab'}
      </button>
    </div>
  </div>
</div>
