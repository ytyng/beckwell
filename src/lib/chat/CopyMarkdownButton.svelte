<script lang="ts">
  // Button that copies the agent's reply as Markdown (CYBERNEURA-DEV-1513).
  // Shown at the top right only while the parent `.reply-block` is hovered; after copying, it shows a check mark for 3 seconds.
  // It looks like the code block copy button (the engine's copy.ts, `.copy-code` in app.css), but
  // the class is separate (`.copy-code` is picked up by the engine's handleCopyClick on conversation clicks, which looks for the adjacent <pre>)
  import { COPIED_MS } from '$ai-chat/copy.ts';
  import { writeClipboard } from './clipboard';

  type Props = { text: string };
  let { text }: Props = $props();

  let copied = $state(false);
  let timer: ReturnType<typeof setTimeout> | undefined;
  // If the tab is closed while waiting for the write, do not create a timer afterwards
  let destroyed = false;

  async function copy() {
    try {
      await writeClipboard(text);
    } catch (e) {
      console.error('Failed to copy:', e);
      return;
    }
    if (destroyed) return;
    clearTimeout(timer);
    copied = true;
    timer = setTimeout(() => (copied = false), COPIED_MS);
  }

  $effect(() => () => {
    destroyed = true;
    clearTimeout(timer);
  });
</script>

<button
  type="button"
  class="copy-reply"
  class:copied
  title={copied ? 'Copied' : 'Copy as Markdown'}
  aria-label={copied ? 'Copied' : 'Copy as Markdown'}
  onclick={copy}
></button>
