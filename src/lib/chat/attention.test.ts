import { describe, expect, it } from 'vitest';
import { AttentionTracker, type AttentionSituation } from './attention';

const idle: AttentionSituation = { state: 'needs-prompt', unanswered: 0, live: true, busy: false, stopped: false, continues: false };
const working: AttentionSituation = { ...idle, state: 'working', busy: true };
const asking: AttentionSituation = { ...working, state: 'needs-answer', unanswered: 1 };
const loading: AttentionSituation = { ...idle, state: 'working', live: false };

const run = (...steps: AttentionSituation[]) => {
  const tracker = new AttentionTracker();
  return steps.map((step) => tracker.update(step));
};

describe('AttentionTracker', () => {
  it('tells the end of a reply once', () => {
    expect(run(idle, working, idle, idle)).toEqual([null, null, 'finished', null]);
  });

  it('tells each wait for an answer once', () => {
    expect(run(idle, working, asking, asking, working, asking, working, idle)).toEqual([null, null, 'waiting', null, null, 'waiting', null, 'finished']);
  });

  it('tells a second request while the first is open, but not that one of them was answered', () => {
    const two = { ...asking, unanswered: 2 };
    expect(run(working, asking, two, asking, working)).toEqual([null, 'waiting', 'waiting', null, null]);
  });

  it('tells the end of a reply that ended with a request left open once that is closed', () => {
    expect(run(working, asking, { ...asking, busy: false }, idle)).toEqual([null, 'waiting', null, 'finished']);
  });

  it('says nothing while starting, reading a past conversation or replaying', () => {
    expect(run(loading, idle)).toEqual([null, null]);
    expect(run(loading, { ...working, live: false }, { ...asking, live: false }, asking)).toEqual([null, null, null, null]);
    // Reconnecting to a session that waits for the same answer
    expect(run(working, asking, { ...asking, live: false }, loading, asking)).toEqual([null, 'waiting', null, null, null]);
  });

  it('tells the end of a turn that was already running when it connected', () => {
    expect(run(loading, working, idle)).toEqual([null, null, 'finished']);
  });

  it('says nothing about a turn the user stopped, and tells the next one', () => {
    expect(run(working, { ...working, stopped: true }, { ...idle, stopped: true })).toEqual([null, null, null]);
    // Stop denies the pending request; one that arrives before the turn ends is not told either
    expect(run(asking, { ...working, stopped: true }, { ...asking, stopped: true }, { ...idle, stopped: true }, working, idle)).toEqual([null, null, null, null, null, 'finished']);
  });

  it('waits until the queue is done', () => {
    expect(run(working, { ...idle, continues: true }, working, idle)).toEqual([null, null, null, 'finished']);
  });

  it('tells the end once a queue that held only an app-side command is done', () => {
    expect(run(working, { ...idle, continues: true }, { ...idle, continues: true }, idle, idle)).toEqual([null, null, null, 'finished', null]);
  });

  it('says nothing when a command runs without a turn', () => {
    expect(run(idle, { ...idle, continues: true }, idle)).toEqual([null, null, null]);
  });

  it('says nothing when the process ends', () => {
    expect(run(working, { ...idle, state: 'stopped', live: false })).toEqual([null, null]);
  });
});
