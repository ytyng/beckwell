<script lang="ts">
  import { onDestroy, tick } from 'svelte';
  import { renderMarkdown } from '$ai-chat/markdown.ts';

  type Props = {
    text: string;
    // 差分が届いている途中か
    streaming?: boolean;
    class?: string;
    // 遅らせた描画の後に呼ぶ (高さが変わるので、呼び出し側がスクロール位置を合わせ直す)
    onRender?: () => void;
  };
  let { text, streaming = false, class: className = '', onRender }: Props = $props();

  // ストリーミング中は差分のたびに全文を解釈し直すことになるので、描画の間隔を空ける
  // (差分ごとに描画すると、処理量が応答の長さの 2 乗で増える)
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
