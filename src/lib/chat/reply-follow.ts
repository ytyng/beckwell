// How far the conversation scrolls by itself when output arrives.
//
// It follows the output only until the first line of the newest reply reaches the top of the log, so that a reply longer than
// the screen can be read from its beginning without scrolling back. Whether to follow at all is decided by the engine's scroll.ts.
import type { ScrollMetrics } from '$ai-chat/scroll.ts';
import type { Item } from '$ai-chat/types.ts';

/**
 * Whether the scrolling stops at the newest reply. Not while something the user sent comes after it: what they sent, and the output
 * before the next reply, are shown at the end
 */
export function stopsAtReply(items: readonly Item[]): boolean {
  const last = items.findLast((item) => item.kind === 'text' || item.kind === 'user' || item.kind === 'command');
  return last?.kind === 'text';
}

/**
 * Where to scroll. replyTop is the scrollTop that puts the reply's first line at the top (null: follow to the end).
 * Never scrolls back up: the user may have read on by themselves.
 * held: it stopped before the end
 */
export function followTarget(metrics: ScrollMetrics, replyTop: number | null): { top: number; held: boolean } {
  const end = Math.max(0, metrics.scrollHeight - metrics.clientHeight);
  const top = Math.max(metrics.scrollTop, Math.min(end, replyTop ?? end));
  return { top, held: end - top > 1 };
}

/** The user scrolled down by themselves from where a long reply was held (the app's own scrolling is already in previous) */
export function movedOn(held: boolean, previous: ScrollMetrics, metrics: ScrollMetrics): boolean {
  return held && metrics.scrollTop > previous.scrollTop;
}
