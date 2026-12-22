<script lang="ts">
  import { onDestroy, tick } from 'svelte';
  import { renderMarkdown } from '$ai-chat/markdown.ts';

  type Props = {
    text: string;
    // Whether deltas are still arriving
    streaming?: boolean;
    class?: string;
    // Called after a deferred render (the height changes, so the caller readjusts the scroll position)
    onRender?: () => void;
  };
  let { text, streaming = false, class: className = '', onRender }: Props = $props();

  // While streaming, every delta means re-parsing the whole text, so space out the renders
  // (rendering on every delta makes the work grow with the square of the reply length)
  const STREAMING_INTERVAL_MS = 100;

  let html = $state('');
  let renderedAt = 0;
  let timer: ReturnType<typeof setTimeout> | undefined;

  function render(source: string) {
    clearTimeout(timer);
    timer = undefined;
    renderedAt = performance.now();
    html = renderMarkdown(source);
  }

  $effect(() => {
    const source = text;
    const wait = streaming ? STREAMING_INTERVAL_MS - (performance.now() - renderedAt) : 0;
    if (wait <= 0) {
      render(source);
    } else if (timer === undefined) {
      timer = setTimeout(async () => {
        render(text);
        await tick();
        onRender?.();
      }, wait);
    }
  });

  onDestroy(() => clearTimeout(timer));
</script>

<div class="markdown break-words {className}">{@html html}</div>
