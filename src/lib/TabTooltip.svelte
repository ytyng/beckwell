<script lang="ts">
  // The tooltip shown right below a background tab when the pointer is over it (CYBERNEURA-DEV-1533).
  // It shows the tab's name (the same text as the hover description) and summary. An upward-pointing tip points at the tab.
  //
  // It is a custom element rather than the HTML title attribute because the native tooltip has a long delay before it appears that
  // cannot be changed, and neither its look nor its position (below the pointer) can be chosen. The delay is 0 (shown the moment the pointer is over it).
  // Showing and hiding (when to remove it) is decided by +page.svelte; this only draws and positions it.
  // Same look as tab-tooltip.ts in cyberneura/astragal (CYBERNEURA-DEV-1467).
  import { placeTooltip } from './tab-tooltip-position';

  type Props = {
    /** The element of the tab the tooltip points at. It is inside the tab bar ([data-annotate="tab-bar"]), which the visible range is measured from */
    anchor: HTMLElement;
    /** The tab's name (may contain line breaks) */
    title: string;
    /** The summary set by the LLM. If there is none, only the name is shown */
    summary?: string;
    /** A value that signals the tab bar's order or widths changed. When it changes, the tooltip is repositioned */
    layoutKey?: unknown;
  };

  let { anchor, title, summary, layoutKey }: Props = $props();

  /** The height of the tip. The tooltip is placed this far from the bottom edge of the tab */
  const ARROW_SIZE = 6;

  let bubble = $state<HTMLDivElement>();
  let top = $state(0);
  let arrowX = $state(0);
  // Do not show it until its position is decided (prevents it flashing at the top left on the first render)
  let placed = $state(false);

  $effect(() => {
    // The width changes when the text changes, so measure again whenever the name, summary, tab or tab bar order changes
    void title;
    void summary;
    void layoutKey;
    const el = bubble;
    if (!el || !anchor.isConnected) return;
    // The tooltip's width shrinks with the space to the right of left, so measure it placed at the left edge
    el.style.left = '0px';
    const rect = anchor.getBoundingClientRect();
    // The tab bar scrolls horizontally, so a tab only partly visible at an edge is pointed at the middle of its visible part
    // (if the hidden part is included, the tip ends up under the + button next to it)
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
    /* Line breaks in the name (the user-set name + the original name) are shown as they are */
    white-space: pre-line;
    overflow-wrap: anywhere;
    /* Do not let the tooltip take the pointer or clicks (the tab content is underneath) */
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

  /* The upward tip. A triangle in the background color is laid 1px offset over a triangle in the border color, so the border looks continuous */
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
