<script lang="ts">
  // The screen opened from About Beckwell in the app menu (CYBERNEURA-DEV-1460).
  // Below "Version N.N.N" it shows "(build date and time, time zone abbreviation)" in the local time of the machine showing it.
  // The standard macOS About panel can only show one line, so this is drawn by the app. The values come from about_info in Rust (src-tauri/src/about.rs).
  // Focus is moved to this dialog because the chat tab's Esc (stopping the response) and Cmd+F ignore keys when focus is
  // outside the tab (same as SettingsModal / CloseTabConfirm)
  import { onDestroy, onMount } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import { rememberFocus, swallowEscapeRepeat, trapTab } from './modal-keys';
  import { builtLine } from './built';

  interface AboutInfo {
    version: string;
    /** Build date and time (Unix seconds, UTC) */
    built_at: number;
    /** The time zone abbreviation at that date and time (tm_zone from tzdata). null when the OS does not have one */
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
        // Show the version even if the date and time cannot be shown (even if Intl throws)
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

  // While it is shown, the input box behind it may take focus (for example when an agent finishes starting), so take it back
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
