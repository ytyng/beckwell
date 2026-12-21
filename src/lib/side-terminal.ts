// How the window is widened, and widths are calculated, for the terminal opened beside a chat tab.
// The window position and size and the screen's work area are in physical pixels; pane widths are in logical pixels (CSS px)
export type Rect = { x: number; y: number; width: number; height: number };

export type SidePlan =
  // Widen the window to window, and use the added part as the terminal pane
  | { kind: 'widen'; window: Rect; paneWidth: number }
  // Keep the window size and split the current content
  | { kind: 'split'; paneWidth: number };

// The pane width when splitting without widening (content and sub-terminal at 2:1. When widening, half the content width is added, so it is also 2:1)
export function splitPaneWidth(contentWidth: number): number {
  return Math.floor(contentWidth / 3);
}

// The minimum widening. If it can only be widened by less than this, split without widening
export const MIN_PANE_WIDTH = 400;
const MIN_CHAT_WIDTH = 320;
const MIN_DRAGGED_PANE_WIDTH = 200;

// Widen by half the current content width (at least MIN_PANE_WIDTH). If the space on the right is not enough, move the window left by the space on the left
export function planSidePane(window: Rect, workArea: Rect, contentWidth: number, scale: number): SidePlan {
  const roomRight = Math.max(0, workArea.x + workArea.width - (window.x + window.width));
  const roomLeft = Math.max(0, window.x - workArea.x);
  const desired = Math.max(MIN_PANE_WIDTH, contentWidth / 2);
  const widen = Math.min(Math.round(desired * scale), roomRight + roomLeft);
  if (widen < MIN_PANE_WIDTH * scale) {
    return { kind: 'split', paneWidth: splitPaneWidth(contentWidth) };
  }
  return {
    kind: 'widen',
    window: { x: window.x - Math.max(0, widen - roomRight), y: window.y, width: window.width + widen, height: window.height },
    paneWidth: Math.floor(widen / scale),
  };
}

// Where to restore the widened window to when the terminal is closed. If the user resized it, do not restore (null).
// If it was only moved, keep the move as it is
export function restoredWindow(original: Rect, applied: Rect, current: Rect): Rect | null {
  if (Math.abs(current.width - applied.width) > 1 || Math.abs(current.height - applied.height) > 1) return null;
  return {
    x: current.x + (original.x - applied.x),
    y: current.y + (original.y - applied.y),
    width: original.width,
    height: original.height,
  };
}

// The pane width when the divider is dragged. Leave a minimum width for both the chat and the pane
export function clampPaneWidth(width: number, containerWidth: number): number {
  const max = Math.max(MIN_DRAGGED_PANE_WIDTH, containerWidth - MIN_CHAT_WIDTH);
  return Math.round(Math.min(max, Math.max(MIN_DRAGGED_PANE_WIDTH, width)));
}
