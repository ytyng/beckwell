<script lang="ts">
  // 裏のタブにポインターを載せた時に、タブの直下に出す吹き出し (CYBERNEURA-DEV-1533)。
  // タブの名前 (ホバーの説明と同じ文字) と要約を出す。上向きのツノでタブを指す。
  //
  // HTML の title 属性ではなく自前の要素にしているのは、ネイティブのツールチップは出るまでの遅延が長く
  // 変えられず、見た目も位置 (ポインターの下) も選べないため。遅延は 0 (載せた瞬間に出す)。
  // 出し入れ (いつ消すか) は +page.svelte が決め、ここは描画と位置合わせだけをする。
  // cyberneura/astragal の tab-tooltip.ts (CYBERNEURA-DEV-1467) と同じ見た目。
  import { placeTooltip } from './tab-tooltip-position';

  type Props = {
    /** 吹き出しが指すタブの要素。タブバー ([data-annotate="tab-bar"]、見えている範囲をそこから測る) の中にある */
    anchor: HTMLElement;
    /** タブの名前 (改行を含むことがある) */
    title: string;
    /** LLM が付けた要約。無ければ名前だけ出す */
    summary?: string;
    /** タブバーの並びや幅が変わったことを知らせる値。変わると置き直す */
    layoutKey?: unknown;
  };

  let { anchor, title, summary, layoutKey }: Props = $props();

  /** ツノの高さ。吹き出しはタブの下端からこれだけ離す */
  const ARROW_SIZE = 6;

  let bubble = $state<HTMLDivElement>();
  let top = $state(0);
  let arrowX = $state(0);
  // 位置が決まるまでは見せない (初回の描画で左上に一瞬出るのを防ぐ)
  let placed = $state(false);

  $effect(() => {
    // 文字が替わると幅が変わるので、名前・要約・タブ・タブバーの並びが替わるたびに測り直す
    void title;
    void summary;
    void layoutKey;
    const el = bubble;
    if (!el || !anchor.isConnected) return;
    // 吹き出しの幅は left から右の余白で縮むので、左端に置いて測る
    el.style.left = '0px';
    const rect = anchor.getBoundingClientRect();
    // タブバーは横にスクロールするので、端で一部だけ見えているタブは見えている範囲の中央を指す
    // (隠れた部分を含めると、ツノが隣の + ボタンの下に来る)
    const clip = (anchor.closest('[data-annotate="tab-bar"]') ?? anchor.parentElement)?.getBoundingClientRect();
    const visibleLeft = clip ? Math.max(rect.left, clip.left) : rect.left;
    const visibleRight = clip ? Math.min(rect.right, clip.right) : rect.right;
    const placement = placeTooltip(visibleLeft, Math.max(0, visibleRight - visibleLeft), el.offsetWidth, document.documentElement.clientWidth);
    arrowX = placement.arrowX;
    top = rect.bottom + ARROW_SIZE;
    el.style.left = `${placement.left}px`;
    placed = true;
  });
</script>

<div
  bind:this={bubble}
  class="tab-tooltip"
  class:placed
  role="tooltip"
  style:top="{top}px"
  style:--arrow-x="{arrowX}px"
>
  <div class="tab-tooltip-title">{title}</div>
  {#if summary}
    <div class="tab-tooltip-summary">{summary}</div>
  {/if}
</div>

<style>
  .tab-tooltip {
    position: fixed;
    z-index: 1000;
    max-width: min(360px, calc(100vw - 16px));
    padding: 6px 10px;
    background: #3a3a3a;
    border: 1px solid #4d4d4d;
    border-radius: 6px;
    box-shadow: 0 4px 12px rgba(0, 0, 0, 0.45);
    color: #e6e6e6;
    font-size: 11px;
    line-height: 16px;
    /* 名前の改行 (利用者が付けた名前 + 元の名前) はそのまま出す */
    white-space: pre-line;
    overflow-wrap: anywhere;
    /* 吹き出しにポインターやクリックを取らせない (下はタブの中身) */
    pointer-events: none;
    visibility: hidden;
  }

  .tab-tooltip.placed {
    visibility: visible;
  }

  .tab-tooltip-title {
    font-weight: 600;
  }

  .tab-tooltip-summary {
    margin-top: 4px;
    color: #b8b8b8;
  }

  /* 上向きのツノ。枠線の色の三角の上に背景色の三角を 1px ずらして重ね、枠線を続けて見せる */
  .tab-tooltip::before,
  .tab-tooltip::after {
    content: '';
    position: absolute;
    left: var(--arrow-x, 50%);
    width: 0;
    height: 0;
    border: 6px solid transparent;
    border-top: none;
    transform: translateX(-50%);
  }

  .tab-tooltip::before {
    top: -6px;
    border-bottom-color: #4d4d4d;
  }

  .tab-tooltip::after {
    top: -5px;
    border-bottom-color: #3a3a3a;
  }
</style>
