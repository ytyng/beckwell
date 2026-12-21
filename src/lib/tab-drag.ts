// タブバーのタブをポインターのドラッグで並べ替える (Svelte の action)。
// HTML の drag and drop を使わないのは、ファイルのドロップを Tauri の WebView (onDragDropEvent) に受け取らせ続けるため
import type { ActionReturn } from 'svelte/action';

const DRAG_THRESHOLD = 5;
const SCROLL_EDGE = 24;
const SCROLL_STEP = 8;

export type TabDragOptions = {
  /** 離した時。source を target の前 (before) か後ろへ移す */
  onMove: (sourceId: number, targetId: number, before: boolean) => void;
  /** しきい値を超えてドラッグが始まった時 */
  onStart?: () => void;
  /** 始まったドラッグが終わった時 (並べ替えた時も、取り消した時も) */
  onEnd?: () => void;
};

type DropTarget = { item: HTMLElement; before: boolean };

/** バーの中の `[data-tab-id]` をドラッグの対象にする。`[data-tab-no-drag]` の中 (× のボタン、名前の入力欄) からは始めない */
export function tabDrag(bar: HTMLElement, initial: TabDragOptions): ActionReturn<TabDragOptions> {
  let options = initial;
  let drag: { item: HTMLElement; pointerId: number; x: number; y: number; started: boolean; cancelled: boolean } | undefined;
  let target: DropTarget | undefined;
  let scrollFrame = 0;

  // 印はクラスではなく data 属性で付ける (Svelte はタブの状態が変わるたびに class を書き直し、足したクラスを消す)
  function markTarget(next?: DropTarget) {
    if (target?.item === next?.item && target?.before === next?.before) return;
    if (target) delete target.item.dataset.tabDrop;
    target = next;
    if (target) target.item.dataset.tabDrop = target.before ? 'before' : 'after';
  }

  function targetAt(x: number, y: number): DropTarget | undefined {
    const rect = bar.getBoundingClientRect();
    if (x < rect.left || x >= rect.right || y < rect.top || y >= rect.bottom) return undefined;
    const items = Array.from(bar.querySelectorAll<HTMLElement>('[data-tab-id]'));
    for (const item of items) {
      const bounds = item.getBoundingClientRect();
      if (bounds.right >= x) return { item, before: x < bounds.left + bounds.width / 2 };
    }
    const last = items.at(-1);
    return last && { item: last, before: false };
  }

  function updateTarget(x: number, y: number) {
    markTarget(targetAt(x, y));
    cancelAnimationFrame(scrollFrame);
    if (!target) return;
    const rect = bar.getBoundingClientRect();
    const edge = Math.min(SCROLL_EDGE, rect.width / 3);
    const delta = x < rect.left + edge ? -SCROLL_STEP : x > rect.right - edge ? SCROLL_STEP : 0;
    if (delta === 0) return;
    scrollFrame = requestAnimationFrame(() => {
      const previous = bar.scrollLeft;
      bar.scrollLeft += delta;
      if (bar.scrollLeft !== previous) updateTarget(x, y);
    });
  }

  function finish() {
    const previous = drag;
    drag = undefined;
    if (previous) delete previous.item.dataset.tabDragging;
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

  // キャプチャはしきい値を超えてから始める (それまでのクリックとダブルクリックはタブのボタンに届く)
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
      drag.item.dataset.tabDragging = '';
      options.onStart?.();
    }
    updateTarget(event.clientX, event.clientY);
  }

  function onPointerUp(event: PointerEvent) {
    if (!drag || event.pointerId !== drag.pointerId) return;
    const source = drag.item;
    // 挿入先は離した位置で決め直す (最後の pointermove の後にタブが増減していることがある)
    const drop = drag.started && !drag.cancelled ? targetAt(event.clientX, event.clientY) : undefined;
    finish();
    if (drop) options.onMove(Number(source.dataset.tabId), Number(drop.item.dataset.tabId), drop.before);
  }

  function onLostCapture(event: PointerEvent) {
    if (event.target === bar && event.pointerId === drag?.pointerId) finish();
  }

  function onPointerCancel(event: PointerEvent) {
    if (event.pointerId === drag?.pointerId) finish();
  }

  // 離すまでの Esc は全部 capture で拾って止める (取り消した後も。チャットタブの Esc は応答を止めるため、そこへ届かせない)。
  // 離すまでキャプチャは残し、離した時に元のタブのクリックにならないようにする
  function onKeyDown(event: KeyboardEvent) {
    if (event.key !== 'Escape' || !drag?.started) return;
    event.preventDefault();
    event.stopPropagation();
    if (drag.cancelled) return;
    drag.cancelled = true;
    delete drag.item.dataset.tabDragging;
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
