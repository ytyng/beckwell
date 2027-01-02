// Reorder the tabs in the tab bar by dragging with the pointer (a Svelte action).
// HTML drag and drop is not used so that file drops keep being received by Tauri's WebView (onDragDropEvent)
import type { ActionReturn } from 'svelte/action';

const DRAG_THRESHOLD = 5;
const SCROLL_EDGE = 24;
const SCROLL_STEP = 8;

export type TabDragOptions = {
  /** The tabs are laid out from top to bottom (the tab bar is on the left) */
  vertical?: boolean;
  /** The tabs that move together with source, source included (only source when not given) */
  movesWith?: (sourceId: number) => number[];
  /** Where a tab released there really goes. null: it cannot go there. The insertion line is drawn at the returned place */
  placeFor?: (sourceId: number, targetId: number, before: boolean) => { id: number; before: boolean } | null;
  /** On release. Move source before (before) or after target */
  onMove: (sourceId: number, targetId: number, before: boolean) => void;
  /** When a drag starts after crossing the threshold */
  onStart?: () => void;
  /** When a started drag ends (whether it reordered or was cancelled) */
  onEnd?: () => void;
};

type DropTarget = { item: HTMLElement; before: boolean };

/** Make `[data-tab-id]` in the bar the drag targets. `[data-tab-inline]` marks those that stand side by side also in a vertical bar. Do not start from inside `[data-tab-no-drag]` (the × button, the name input box) */
export function tabDrag(bar: HTMLElement, initial: TabDragOptions): ActionReturn<TabDragOptions> {
  let options = initial;
  let drag: { item: HTMLElement; pointerId: number; x: number; y: number; started: boolean; cancelled: boolean } | undefined;
  let target: DropTarget | undefined;
  let scrollFrame = 0;

  // Mark with a data attribute rather than a class (Svelte rewrites class whenever a tab's state changes and removes added classes)
  function markTarget(next?: DropTarget) {
    if (target?.item === next?.item && target?.before === next?.before) return;
    if (target) delete target.item.dataset.tabDrop;
    target = next;
    if (target) target.item.dataset.tabDrop = target.before ? 'before' : 'after';
  }

  const idOf = (item: HTMLElement) => Number(item.dataset.tabId);

  function targetAt(x: number, y: number, source: HTMLElement): DropTarget | undefined {
    const hit = itemAt(x, y);
    if (!hit || !options.placeFor) return hit;
    const place = options.placeFor(idOf(source), idOf(hit.item), hit.before);
    const item = place && bar.querySelector<HTMLElement>(`[data-tab-id="${place.id}"]`);
    return item ? { item, before: place.before } : undefined;
  }

  function markDragged(source?: HTMLElement) {
    const ids = source && (options.movesWith?.(idOf(source)) ?? [idOf(source)]);
    for (const item of bar.querySelectorAll<HTMLElement>('[data-tab-id]')) {
      if (ids?.includes(idOf(item))) item.dataset.tabDragging = '';
      else delete item.dataset.tabDragging;
    }
  }

  function itemAt(x: number, y: number): DropTarget | undefined {
    const rect = bar.getBoundingClientRect();
    if (x < rect.left || x >= rect.right || y < rect.top || y >= rect.bottom) return undefined;
    const items = Array.from(bar.querySelectorAll<HTMLElement>('[data-tab-id]'));
    if (options.vertical) {
      // A tab and the sub-agents after it share a row
      const top = items.find((item) => item.getBoundingClientRect().bottom >= y)?.getBoundingClientRect().top;
      const row = items.filter((item) => item.getBoundingClientRect().top === top);
      const item = row.find((candidate) => candidate.getBoundingClientRect().right >= x) ?? row.at(-1);
      if (item) {
        const bounds = item.getBoundingClientRect();
        return { item, before: 'tabInline' in item.dataset ? x < bounds.left + bounds.width / 2 : y < bounds.top + bounds.height / 2 };
      }
    } else {
      for (const item of items) {
        const bounds = item.getBoundingClientRect();
        if (bounds.right >= x) return { item, before: x < bounds.left + bounds.width / 2 };
      }
    }
    const last = items.at(-1);
    return last && { item: last, before: false };
  }

  function updateTarget(x: number, y: number) {
    if (!drag) return;
    markTarget(targetAt(x, y, drag.item));
    cancelAnimationFrame(scrollFrame);
    // Scrolls also over a tab it cannot go to, because its own place can be further on
    if (!itemAt(x, y)) return;
    const rect = bar.getBoundingClientRect();
    const [at, start, end] = options.vertical ? [y, rect.top, rect.bottom] : [x, rect.left, rect.right];
    const scroll = options.vertical ? 'scrollTop' : 'scrollLeft';
    const edge = Math.min(SCROLL_EDGE, (end - start) / 3);
    const delta = at < start + edge ? -SCROLL_STEP : at > end - edge ? SCROLL_STEP : 0;
    if (delta === 0) return;
    scrollFrame = requestAnimationFrame(() => {
      const previous = bar[scroll];
      bar[scroll] += delta;
      if (bar[scroll] !== previous) updateTarget(x, y);
    });
  }

  function finish() {
    const previous = drag;
    drag = undefined;
    if (previous?.started) markDragged();
    markTarget();
    cancelAnimationFrame(scrollFrame);
    if (previous && bar.hasPointerCapture(previous.pointerId)) bar.releasePointerCapture(previous.pointerId);
    if (previous?.started) options.onEnd?.();
  }

  function onPointerDown(event: PointerEvent) {
    if (event.button !== 0 || !event.isPrimary || !(event.target instanceof Element)) return;
    const item = event.target.closest<HTMLElement>('[data-tab-id]');
    if (!item || !bar.contains(item) || event.target.closest('[data-tab-no-drag]')) return;
    finish();
    drag = { item, pointerId: event.pointerId, x: event.clientX, y: event.clientY, started: false, cancelled: false };
  }

  // Start the capture only after crossing the threshold (clicks and double-clicks before that reach the tab's button)
  function onPointerMove(event: PointerEvent) {
    if (!drag || event.pointerId !== drag.pointerId) return;
    if ((event.buttons & 1) === 0) {
      finish();
      return;
    }
    if (drag.cancelled) return;
    if (!drag.started) {
      if (Math.hypot(event.clientX - drag.x, event.clientY - drag.y) < DRAG_THRESHOLD) return;
      drag.started = true;
      bar.setPointerCapture(event.pointerId);
      markDragged(drag.item);
      options.onStart?.();
    }
    updateTarget(event.clientX, event.clientY);
  }

  function onPointerUp(event: PointerEvent) {
    if (!drag || event.pointerId !== drag.pointerId) return;
    const source = drag.item;
    // Decide the insertion point again from the release position (tabs may have been added or removed after the last pointermove)
    const drop = drag.started && !drag.cancelled ? targetAt(event.clientX, event.clientY, source) : undefined;
    finish();
    if (drop) options.onMove(idOf(source), idOf(drop.item), drop.before);
  }

  function onLostCapture(event: PointerEvent) {
    if (event.target === bar && event.pointerId === drag?.pointerId) finish();
  }

  function onPointerCancel(event: PointerEvent) {
    if (event.pointerId === drag?.pointerId) finish();
  }

  // Catch and stop every Esc with capture until release (even after cancelling. Esc in a chat tab stops the response, so do not let it reach there).
  // Keep the capture until release, so that the release does not become a click on the original tab
  function onKeyDown(event: KeyboardEvent) {
    if (event.key !== 'Escape' || !drag?.started) return;
    event.preventDefault();
    event.stopPropagation();
    if (drag.cancelled) return;
    drag.cancelled = true;
    markDragged();
    markTarget();
    cancelAnimationFrame(scrollFrame);
  }

  bar.addEventListener('pointerdown', onPointerDown);
  bar.addEventListener('lostpointercapture', onLostCapture);
  window.addEventListener('pointermove', onPointerMove);
  window.addEventListener('pointerup', onPointerUp);
  window.addEventListener('pointercancel', onPointerCancel);
  window.addEventListener('blur', finish);
  window.addEventListener('keydown', onKeyDown, true);

  return {
    update(next) {
      options = next;
    },
    destroy() {
      finish();
      bar.removeEventListener('pointerdown', onPointerDown);
      bar.removeEventListener('lostpointercapture', onLostCapture);
      window.removeEventListener('pointermove', onPointerMove);
      window.removeEventListener('pointerup', onPointerUp);
      window.removeEventListener('pointercancel', onPointerCancel);
      window.removeEventListener('blur', finish);
      window.removeEventListener('keydown', onKeyDown, true);
    },
  };
}
