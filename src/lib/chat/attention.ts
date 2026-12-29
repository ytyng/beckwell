import type { AgentState } from './waiting';

// When to tell the user, with an OS notification, that a chat tab needs them (CYBERNEURA-DEV-1708).
// This decides only whether something worth telling happened. Whether the user is already looking at the tab, and
// the settings, are the page's side (notifyAttention in +page.svelte).

/** finished: the reply ended. waiting: a permission request or a question is waiting for an answer */
export type Attention = 'finished' | 'waiting';

export type AttentionSituation = {
  state: AgentState;
  /** The number of requests and questions without an answer. A new one is told even while an older one is still open */
  unanswered: number;
  /** The past conversation or the replay of a persistent session has been laid out, and what happens from here is new */
  live: boolean;
  busy: boolean;
  /** The user pressed Stop in this turn */
  stopped: boolean;
  /** The queue is about to send the next instruction by itself, an instruction is waiting for its attachments, or an app-side command is running */
  continues: boolean;
};

/** Watches one chat tab. Call update each time the situation changes */
export class AttentionTracker {
  #before: AttentionSituation | null = null;
  // The reply ended while the queue was still going. If the queue turns out to hold nothing that starts a turn
  // (only an app-side command, or it was emptied), the end is told then
  #finishOwed = false;

  update(now: AttentionSituation): Attention | null {
    const before = this.#before;
    this.#before = now;
    if (!now.live || !before?.live) {
      this.#finishOwed = false;
      return null;
    }
    if (now.busy) this.#finishOwed = false;
    else if (before.busy) this.#finishOwed = !now.stopped;
    if (now.state === 'needs-answer') return now.unanswered > before.unanswered && !now.stopped ? 'waiting' : null;
    if (!this.#finishOwed || now.continues || now.state !== 'needs-prompt') return null;
    this.#finishOwed = false;
    return 'finished';
  }
}
