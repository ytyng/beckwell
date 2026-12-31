import { describe, expect, it } from 'vitest';
import type { Item } from '$ai-chat/types.ts';
import { followTarget, movedOn, stopsAtReply } from './reply-follow';

const item = (kind: string) => ({ kind }) as Item;
const at = (scrollTop: number, scrollHeight = 2000, clientHeight = 600) => ({ scrollTop, scrollHeight, clientHeight });

describe('stopsAtReply', () => {
  it('stops at a reply, also when tools and a question come after it', () => {
    expect(stopsAtReply(['user', 'text', 'tool_use', 'question', 'result'].map(item))).toBe(true);
  });

  it('follows to the end while no reply has come after what the user sent', () => {
    expect(stopsAtReply([])).toBe(false);
    expect(stopsAtReply(['text', 'user', 'thinking', 'tool_use'].map(item))).toBe(false);
    expect(stopsAtReply(['text', 'command'].map(item))).toBe(false);
  });
});

describe('followTarget', () => {
  it('goes to the end while the reply fits on the screen', () => {
    expect(followTarget(at(0), 1500)).toEqual({ top: 1400, held: false });
  });

  it('stops with the first line of a long reply at the top', () => {
    expect(followTarget(at(0), 900)).toEqual({ top: 900, held: true });
  });

  it('does not scroll back up when the user has read on', () => {
    expect(followTarget(at(1100), 900)).toEqual({ top: 1100, held: true });
  });

  it('goes to the end without a reply to stop at, and stays at 0 when everything fits', () => {
    expect(followTarget(at(0), null)).toEqual({ top: 1400, held: false });
    expect(followTarget(at(0, 500), null)).toEqual({ top: 0, held: false });
  });
});

describe('movedOn', () => {
  it('is only a move down from where a long reply was held', () => {
    expect(movedOn(true, at(900), at(1000))).toBe(true);
    expect(movedOn(true, at(900), at(900))).toBe(false);
    expect(movedOn(false, at(900), at(1000))).toBe(false);
  });
});
