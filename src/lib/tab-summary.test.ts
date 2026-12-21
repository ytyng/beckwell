import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { CHAT_CONTENT_CHARS, chatSummaryText, IDLE_MS, TabSummarizer, type TabSummary } from './tab-summary';
import type { Item } from '$ai-chat/types.ts';

const INTERVAL_MS = 60_000;

function setup(generate: (content: string, otherTitles: string[]) => Promise<TabSummary>) {
  const titles = new Map<number, string>();
  const applied = new Map<number, { title?: string; summary: string; error?: boolean; key?: string | null }>();
  const summarizer = new TabSummarizer({
    intervalMs: INTERVAL_MS,
    generate,
    apply: (id, result) => {
      applied.set(id, result);
      if (result.title) titles.set(id, result.title);
    },
    title: (id) => titles.get(id) ?? `Tab ${id}`,
  });
  return { summarizer, applied, titles };
}

// Advance through the scheduled timers and the cleanup of the generation Promise
async function advance(ms: number) {
  await vi.advanceTimersByTimeAsync(ms);
}

describe('TabSummarizer', () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  it('waits until the tab is quiet, then sends once with the other tab names', async () => {
    const generate = vi.fn(async (content: string) => ({ title: content.split('\n')[0], summary: 's' }));
    const { summarizer, applied } = setup(generate);
    let text = '$ cargo test';
    summarizer.track(1, () => text);
    summarizer.track(2, () => '$ vim');

    for (let i = 0; i < 5; i++) {
      summarizer.touch(1);
      await advance(IDLE_MS - 1);
    }
    expect(generate).not.toHaveBeenCalled();
    await advance(1);

    expect(generate).toHaveBeenCalledTimes(1);
    expect(generate).toHaveBeenCalledWith('$ cargo test', ['Tab 2']);
    expect(applied.get(1)).toEqual({ title: '$ cargo test', summary: 's', key: null });

    // Changes inside the interval are sent together once the interval has passed
    text = '$ cargo test\nok';
    summarizer.touch(1);
    await advance(IDLE_MS);
    expect(generate).toHaveBeenCalledTimes(1);
    await advance(INTERVAL_MS);
    expect(generate).toHaveBeenCalledTimes(2);
  });

  it('passes the key taken with the text, even if it changes while the summary is generated', async () => {
    // Arrange
    let finish: (summary: TabSummary) => void = () => {};
    const generate = vi.fn(() => new Promise<TabSummary>((resolve) => (finish = resolve)));
    const { summarizer, applied } = setup(generate);
    let session: string | null = 'session-a';
    summarizer.track(1, () => 'conversation of a', () => true, () => session);
    summarizer.touch(1);
    await advance(IDLE_MS);

    // Act: the ID changes while waiting for generation, through /clear or switching to another session
    session = 'session-b';
    finish({ title: 'A', summary: 'about a' });
    await advance(0);

    // Assert
    expect(generate).toHaveBeenCalledTimes(1);
    expect(applied.get(1)).toEqual({ title: 'A', summary: 'about a', key: 'session-a' });
  });

  it('sends the same text again for another session', async () => {
    // Arrange
    const generate = vi.fn(async () => ({ title: 't', summary: 's' }));
    const { summarizer, applied } = setup(generate);
    let session = 'session-a';
    summarizer.track(1, () => 'same', () => true, () => session);
    summarizer.touch(1);
    await advance(IDLE_MS);

    // Act
    session = 'session-b';
    summarizer.touch(1);
    await advance(INTERVAL_MS);

    // Assert
    expect(generate).toHaveBeenCalledTimes(2);
    expect(applied.get(1)?.key).toBe('session-b');
  });

  it('does not resend text that has not changed', async () => {
    const generate = vi.fn(async () => ({ title: 't', summary: 's' }));
    const { summarizer } = setup(generate);
    summarizer.track(1, () => 'same');
    summarizer.touch(1);
    await advance(IDLE_MS);
    summarizer.touch(1);
    await advance(INTERVAL_MS + IDLE_MS);
    expect(generate).toHaveBeenCalledTimes(1);
  });

  it('runs one generation at a time', async () => {
    let running = 0;
    let most = 0;
    const generate = vi.fn(async () => {
      running++;
      most = Math.max(most, running);
      await new Promise((resolve) => setTimeout(resolve, 1_000));
      running--;
      return { title: 't', summary: 's' };
    });
    const { summarizer } = setup(generate);
    for (const id of [1, 2, 3]) {
      summarizer.track(id, () => `tab ${id}`);
      summarizer.touch(id);
    }
    await advance(IDLE_MS + 5_000);
    expect(generate).toHaveBeenCalledTimes(3);
    expect(most).toBe(1);
  });

  it('takes a queued tab off the queue when it changes again', async () => {
    let release: () => void = () => {};
    const generate = vi.fn(
      () => new Promise<TabSummary>((resolve) => (release = () => resolve({ title: 't', summary: 's' }))),
    );
    const { summarizer } = setup(generate);
    summarizer.track(1, () => 'one');
    summarizer.track(2, () => 'two');
    summarizer.touch(1);
    summarizer.touch(2);
    await advance(IDLE_MS);
    // 2 is in the queue while 1 is being generated. If 2's content changes, it is not sent until it goes quiet again
    expect(generate).toHaveBeenCalledTimes(1);
    summarizer.touch(2);
    release();
    await advance(IDLE_MS - 1);
    expect(generate).toHaveBeenCalledTimes(1);
    await advance(1);
    expect(generate).toHaveBeenCalledTimes(2);
  });

  it('keeps the name and shows the reason when generation fails', async () => {
    const generate = vi.fn(async () => {
      throw 'claude: command not found';
    });
    const { summarizer, applied } = setup(generate);
    summarizer.track(1, () => 'x');
    summarizer.touch(1);
    await advance(IDLE_MS);
    expect(applied.get(1)).toEqual({ summary: 'Could not summarize this tab: claude: command not found', error: true });
  });

  it('retries the same text after a failure, once the tab changes again', async () => {
    let fail = true;
    const generate = vi.fn(async () => {
      if (fail) throw 'not logged in';
      return { title: 't', summary: 'ok' };
    });
    const { summarizer, applied } = setup(generate);
    summarizer.track(1, () => 'same');
    summarizer.touch(1);
    await advance(IDLE_MS);
    expect(applied.get(1)?.error).toBe(true);
    fail = false;
    summarizer.touch(1);
    await advance(INTERVAL_MS + IDLE_MS);
    expect(generate).toHaveBeenCalledTimes(2);
    expect(applied.get(1)).toEqual({ title: 't', summary: 'ok', key: null });
  });

  it('holds a tab that is not quiet until it is touched again', async () => {
    const generate = vi.fn(async () => ({ title: 't', summary: 's' }));
    const { summarizer } = setup(generate);
    let busy = true;
    summarizer.track(1, () => 'streaming', () => !busy);
    summarizer.touch(1);
    await advance(IDLE_MS * 3);
    expect(generate).not.toHaveBeenCalled();
    busy = false;
    summarizer.touch(1);
    await advance(IDLE_MS);
    expect(generate).toHaveBeenCalledTimes(1);
  });

  it('drops the result for a tab closed while waiting', async () => {
    let release: () => void = () => {};
    const generate = vi.fn(
      () => new Promise<TabSummary>((resolve) => (release = () => resolve({ title: 'late', summary: 's' }))),
    );
    const { summarizer, applied } = setup(generate);
    summarizer.track(1, () => 'x');
    summarizer.touch(1);
    await advance(IDLE_MS);
    summarizer.untrack(1);
    release();
    await advance(0);
    expect(applied.has(1)).toBe(false);
  });

  it('ignores tabs it does not track and empty text', async () => {
    const generate = vi.fn(async () => ({ title: 't', summary: 's' }));
    const { summarizer } = setup(generate);
    summarizer.touch(9);
    summarizer.track(1, () => '   ');
    summarizer.touch(1);
    await advance(IDLE_MS);
    expect(generate).not.toHaveBeenCalled();
  });
});

describe('chatSummaryText', () => {
  it('keeps the conversation and tool names, not thinking or notes', () => {
    const items: Item[] = [
      { kind: 'note', text: 'Started', level: 'info' },
      { kind: 'user', text: 'fix the build' },
      { kind: 'thinking', text: 'secret plan', streaming: false },
      { kind: 'tool_use', toolUseId: 'a', name: 'Bash', input: {}, result: 'ok', isError: true },
      { kind: 'text', text: 'Done.', streaming: false },
    ];
    expect(chatSummaryText(items)).toBe('User: fix the build\nTool Bash (failed)\nAssistant: Done.');
  });

  it('keeps the newest side of a long conversation', () => {
    const items: Item[] = [
      { kind: 'user', text: 'old '.repeat(CHAT_CONTENT_CHARS) },
      { kind: 'text', text: 'newest', streaming: false },
    ];
    const text = chatSummaryText(items);
    expect(text).toHaveLength(CHAT_CONTENT_CHARS);
    expect(text.endsWith('Assistant: newest')).toBe(true);
  });
});
