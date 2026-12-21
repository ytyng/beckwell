// Automatic generation of tab names and summaries (tabSummary in config.yaml; CYBERNEURA-DEV-1198).
//
// Pass the recent text of tabs whose content changed to Rust (tab_summary.rs), and have the LLM make a name and summary.
// The name goes on the tab bar, and the summary goes in the hover description or in the strip under the tab bar (tabSummary.display).
// It follows the same approach as tab-summary.ts in cyberneura/astragal (CYBERNEURA-DEV-1197); only when to send is decided here.
//
// - Send only tabs that have not moved for IDLE_MS since their content changed. Sending in the middle of output or streaming
//   goes stale right away, and CLI launches pile up
// - At most once per intervalSeconds for the same tab. Do not send if the text is the same as last time
// - Only one generation at a time (a CLI provider takes from a few seconds to tens of seconds per run)
// - If the content changes after the tab has entered the queue, take it out of the queue and wait again
// - The name width and duplicates with other tabs are evened out on the Rust side (the current names of other tabs are passed along)
//
// The page (+page.svelte) depends on Tauri and cannot be mounted in vitest, so this is written to depend on neither Tauri nor the DOM,
// and is tested by swapping out invoke and the timers (tab-summary.test.ts).

import type { Item } from '$ai-chat/types.ts';

export type TabSummaryDisplay = 'tooltip' | 'bar';
export type TabSummaryConfig = { enabled: boolean; display: TabSummaryDisplay; intervalSeconds: number };
export type TabSummary = { title: string; summary: string };

// How long to wait after the content changes before sending
export const IDLE_MS = 5_000;
// The number of lines to send for a terminal tab (from the end of the normal buffer). Chat tabs are trimmed to about this many characters
export const CONTENT_LINES = 120;
export const CHAT_CONTENT_CHARS = 8_000;

export type SummarizerOptions = {
  intervalMs: number;
  idleMs?: number;
  // tab_summary_generate on the Rust side
  generate: (content: string, otherTitles: string[]) => Promise<TabSummary>;
  // Apply the generated name and summary (or, on failure, the reason in error). key is the track's key at the time the content was taken
  apply: (id: number, result: { title?: string; summary: string; error?: boolean; key?: string | null }) => void;
  // The name currently shown on the tab
  title: (id: number) => string;
  now?: () => number;
  setTimer?: (callback: () => void, ms: number) => unknown;
  clearTimer?: (timer: unknown) => void;
  onError?: (error: unknown) => void;
};

type Tracked = {
  text: () => string;
  // Whether it is OK to send (chat tabs do not send in the middle of a response. touch is called when the response ends)
  quiet: () => boolean;
  // What the content is a summary of (the chat tab's session ID). It can switch to another session while waiting for generation, so take it together with the content
  key: () => string | null;
  dirty: boolean;
  // When it was last sent (ms). 0 means never sent
  lastRun: number;
  // What was sent last time (key and content)
  lastContent: string;
  timer: unknown;
};

export class TabSummarizer {
  private readonly tabs = new Map<number, Tracked>();
  private readonly queue: number[] = [];
  private running = false;
  private disposed = false;
  private readonly idleMs: number;
  private readonly now: () => number;
  private readonly setTimer: (callback: () => void, ms: number) => unknown;
  private readonly clearTimer: (timer: unknown) => void;

  constructor(private readonly options: SummarizerOptions) {
    this.idleMs = options.idleMs ?? IDLE_MS;
    this.now = options.now ?? Date.now;
    this.setTimer = options.setTimer ?? ((callback, ms) => setTimeout(callback, ms));
    this.clearTimer = options.clearTimer ?? ((timer) => clearTimeout(timer as ReturnType<typeof setTimeout>));
  }

  // Start tracking a tab. text returns its recent content at that moment. Nothing is sent while quiet is false
  track(id: number, text: () => string, quiet: () => boolean = () => true, key: () => string | null = () => null) {
    if (this.disposed || this.tabs.has(id)) return;
    this.tabs.set(id, { text, quiet, key, dirty: false, lastRun: 0, lastContent: '', timer: undefined });
  }

  untrack(id: number) {
    const tab = this.tabs.get(id);
    if (!tab) return;
    this.clearTimer(tab.timer);
    this.tabs.delete(id);
    this.dropFromQueue(id);
  }

  // Called when a tab's content changes (terminal output, a chat item being added, or a response ending)
  touch(id: number) {
    const tab = this.tabs.get(id);
    if (!tab) return;
    tab.dirty = true;
    this.dropFromQueue(id);
    this.schedule(id, tab, this.idleMs);
  }

  dispose() {
    this.disposed = true;
    for (const id of [...this.tabs.keys()]) this.untrack(id);
  }

  private dropFromQueue(id: number) {
    const index = this.queue.indexOf(id);
    if (index !== -1) this.queue.splice(index, 1);
  }

  private schedule(id: number, tab: Tracked, delay: number) {
    this.clearTimer(tab.timer);
    tab.timer = this.setTimer(() => this.onIdle(id, tab), delay);
  }

  private onIdle(id: number, tab: Tracked) {
    if (this.tabs.get(id) !== tab || !tab.dirty) return;
    // In the middle of a response (when 5 seconds pass with the item count unchanged during streaming), do not send. Leave it dirty,
    // and wait again on the touch at the end of the response
    if (!tab.quiet()) return;
    const wait = tab.lastRun + this.options.intervalMs - this.now();
    if (tab.lastRun !== 0 && wait > 0) {
      // Wait until the interval has passed. Changes in the meantime stay dirty and are sent together after the wait
      this.schedule(id, tab, wait);
      return;
    }
    if (!this.queue.includes(id)) this.queue.push(id);
    void this.drain();
  }

  private async drain() {
    if (this.running) return;
    this.running = true;
    try {
      for (let id = this.queue.shift(); id !== undefined; id = this.queue.shift()) {
        const tab = this.tabs.get(id);
        if (tab) await this.run(id, tab);
      }
    } finally {
      this.running = false;
    }
  }

  private async run(id: number, tab: Tracked) {
    tab.dirty = false;
    const content = tab.text().trim();
    const key = tab.key();
    // Send even the same text if it is a different session (to remember it as that session's summary)
    const sent = `${key ?? ''}\n${content}`;
    if (!content || sent === tab.lastContent) return;
    tab.lastRun = this.now();
    tab.lastContent = sent;
    const otherTitles = [...this.tabs.keys()].filter((other) => other !== id).map((other) => this.options.title(other));
    try {
      const result = await this.options.generate(content, otherTitles);
      // If the tab was closed while waiting, drop it
      if (this.tabs.get(id) !== tab) return;
      this.options.apply(id, { title: result.title, summary: result.summary, key });
    } catch (error) {
      if (this.tabs.get(id) !== tab) return;
      // Send again after the next change even if the content is the same (so that a failure message does not stay after logging in again or fixing the settings)
      tab.lastContent = '';
      // Keep the name, and show the reason for the failure where the summary goes (so that a missing CLI or not being logged in gets noticed)
      this.options.onError?.(error);
      this.options.apply(id, { summary: `Could not summarize this tab: ${String(error)}`, error: true });
    }
  }
}

// Turn a chat tab's conversation into the text passed for the summary. Keep the newest CHAT_CONTENT_CHARS characters.
// Thinking and notes are left out (thinking is just long, and notes are the app's own display)
export function chatSummaryText(items: readonly Item[]): string {
  const lines: string[] = [];
  for (const item of items) {
    if (item.kind === 'user') lines.push(`User: ${item.text}`);
    else if (item.kind === 'text') lines.push(`Assistant: ${item.text}`);
    else if (item.kind === 'tool_use') lines.push(`Tool ${item.name}${item.isError ? ' (failed)' : ''}`);
  }
  const text = lines.join('\n').trim();
  return text.length > CHAT_CONTENT_CHARS ? text.slice(text.length - CHAT_CONTENT_CHARS) : text;
}
