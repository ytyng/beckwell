<script lang="ts">
  // アプリのメニューの About Beckwell で開く画面 (CYBERNEURA-DEV-1460)。
  // 「Version N.N.N」の下に「(ビルド日時 タイムゾーン略称)」を表示しているマシンのローカル時刻で出す。
  // macOS 標準の About パネルは 1 行しか出せないので自前で出す。値は Rust の about_info (src-tauri/src/about.rs)。
  // フォーカスを自分に移すのは、チャットタブの Esc (応答の中止) や Cmd+F がタブの外にフォーカスがあるキーを
  // 無視するため (SettingsModal / CloseTabConfirm と同じ)
  import { onDestroy, onMount } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import { rememberFocus, swallowEscapeRepeat, trapTab } from './modal-keys';
  import { builtLine } from './built';

  interface AboutInfo {
    version: string;
    /** ビルド日時 (Unix 秒、UTC) */
    built_at: number;
    /** その日時でのタイムゾーン略称 (tzdata の tm_zone)。OS が持たない時は null */
    zone: string | null;
  }

  interface Props {
    onClose: () => void;
    /** Give the focus back to where it was when this screen closes (false when Settings is behind: it takes the focus itself) */
    restoreFocus?: boolean;
  }

  let { onClose, restoreFocus = true }: Props = $props();

  // Taken before the focus moves to the Close button
  const giveFocusBack = rememberFocus();
  onDestroy(() => {
    if (restoreFocus) giveFocusBack();
  });

  let version = $state<string | null>(null);
  let built = $state<string | null>(null);
  let loadError = $state<string | null>(null);
  let dialog = $state<HTMLDivElement | null>(null);
  let closeButton = $state<HTMLButtonElement | null>(null);

  onMount(() => {
    closeButton?.focus();
    void (async () => {
      try {
        const info = await invoke<AboutInfo>('about_info');
        version = info.version;
        // 日時を出せなくても (Intl が投げても) バージョンは出す
        try {
          built = builtLine(new Date(info.built_at * 1000), info.zone);
        } catch (e) {
          console.error('beckwell: could not show the build time', e);
        }
      } catch (e) {
        loadError = String(e);
      }
    })();
  });

  function handleKeydown(event: KeyboardEvent) {
    if (event.key === 'Escape') {
      event.preventDefault();
      event.stopPropagation();
      // The held key repeats after this screen is gone; keep the repeats away from the chat tab's Esc
      swallowEscapeRepeat();
      onClose();
      return;
    }
    trapTab(event, dialog);
  }

  // 出している間に後ろの入力欄がフォーカスを取ることがある (エージェントの起動が終わった時など) ので戻す
  function handleFocusIn(event: FocusEvent) {
    if (event.target instanceof Node && dialog && !dialog.contains(event.target)) closeButton?.focus();
  }
</script>

<svelte:window onkeydowncapture={handleKeydown} onfocusincapture={handleFocusIn} />

<div
  class="fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4"
  role="presentation"
  data-modal
  data-annotate="backdrop-about"
  onclick={(e) => {
    if (e.target === e.currentTarget) onClose();
  }}
>
  <div
    class="flex w-full max-w-xs flex-col items-center gap-1 rounded-lg border border-[#3a3a3a] bg-[#1c1c1c] p-5 text-center text-[#d4d4d4] shadow-xl"
    role="dialog"
    aria-modal="true"
    aria-labelledby="about-title"
    bind:this={dialog}
  >
    <div id="about-title" class="mb-1 text-base font-semibold">Beckwell</div>
    {#if loadError}
      <p class="text-xs text-[#f87171]">{loadError}</p>
    {:else if version !== null}
      <div class="text-xs" data-annotate="text-about-version">Version {version}</div>
      {#if built}
        <div class="text-xs text-[#a3a3a3]" data-annotate="text-about-built">{built}</div>
      {/if}
    {/if}
    <button
      type="button"
      class="mt-3 rounded border border-[#4a4a4a] px-3 py-1 text-xs text-[#d4d4d4] outline-none hover:bg-[#2a2a2a] focus-visible:ring-2 focus-visible:ring-[#e0b36a]"
      data-annotate="button-about-close"
      bind:this={closeButton}
      onclick={onClose}
    >
      Close
    </button>
  </div>
</div>
