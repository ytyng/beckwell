<script lang="ts">
  // エージェントの応答を Markdown のままコピーするボタン (CYBERNEURA-DEV-1513)。
  // 親の `.reply-block` にホバーした時だけ右上に出し、コピーしたら 3 秒チェックマークにする。
  // 見た目はコードブロックのコピーボタン (エンジンの copy.ts、app.css の `.copy-code`) と揃えるが、
  // クラスは分ける (`.copy-code` は会話の click でエンジンの handleCopyClick が拾い、隣の <pre> を探すため)
  import { COPIED_MS } from '$ai-chat/copy.ts';
  import { writeClipboard } from './clipboard';

  type Props = { text: string };
  let { text }: Props = $props();

  let copied = $state(false);
  let timer: ReturnType<typeof setTimeout> | undefined;
  // 書き込みを待つ間にタブが閉じられたら、後からタイマーを作らない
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
