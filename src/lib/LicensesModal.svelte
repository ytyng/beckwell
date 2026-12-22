<script lang="ts">
  // Third-Party Licenses in the app menu: the licenses of the third-party code and assets Beckwell
  // ships (THIRD-PARTY-NOTICES.txt, embedded into the binary at build time and returned by the Rust
  // command third_party_notices in src-tauri/src/notices.rs). Same look and focus handling as
  // AboutModal: the focus moves here because the chat tab's Esc (stop the reply) and Cmd+F ignore
  // keys whose focus is outside the tab.
  import { onDestroy, onMount } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import { rememberFocus, swallowEscapeRepeat, trapTab } from './modal-keys';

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

  let notices = $state<string | null>(null);
  let loadError = $state<string | null>(null);
  let dialog = $state<HTMLDivElement | null>(null);
  let closeButton = $state<HTMLButtonElement | null>(null);

  onMount(() => {
    closeButton?.focus();
    void (async () => {
      try {
        notices = await invoke<string>('third_party_notices');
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

  // An input behind the screen can take the focus while it is shown (when an agent finishes
  // starting, for example), so take it back
  function handleFocusIn(event: FocusEvent) {
    if (event.target instanceof Node && dialog && !dialog.contains(event.target)) closeButton?.focus();
  }
</script>

<svelte:window onkeydowncapture={handleKeydown} onfocusincapture={handleFocusIn} />

<div
  class="fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4"
  role="presentation"
  data-modal
  data-annotate="backdrop-licenses"
  onclick={(e) => {
    if (e.target === e.currentTarget) onClose();
  }}
>
  <div
    class="flex max-h-full w-full max-w-3xl flex-col gap-3 rounded-lg border border-[#3a3a3a] bg-[#1c1c1c] p-5 text-[#d4d4d4] shadow-xl"
    role="dialog"
    aria-modal="true"
    aria-labelledby="licenses-title"
    bind:this={dialog}
  >
    <div id="licenses-title" class="text-base font-semibold">Third-Party Licenses</div>
    {#if loadError}
      <p class="text-xs text-[#f87171]">{loadError}</p>
    {:else if notices !== null}
      <!-- tabindex so that the text can be scrolled with the keyboard -->
      <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
      <pre
        class="min-h-0 flex-1 overflow-auto rounded border border-[#2e2e2e] bg-[#141414] p-3 font-mono text-[11px] leading-snug whitespace-pre-wrap text-[#c8c8c8] select-text"
        tabindex="0"
        data-annotate="text-licenses">{notices}</pre>
    {/if}
    <div class="flex justify-end">
      <button
        type="button"
        class="rounded border border-[#4a4a4a] px-3 py-1 text-xs text-[#d4d4d4] outline-none hover:bg-[#2a2a2a] focus-visible:ring-2 focus-visible:ring-[#e0b36a]"
        data-annotate="button-licenses-close"
        bind:this={closeButton}
        onclick={onClose}
      >
        Close
      </button>
    </div>
  </div>
</div>
