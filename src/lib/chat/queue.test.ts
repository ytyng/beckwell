import { describe, expect, it } from 'vitest';
import { addQueued, createQueued, hasEarlier, hasSendable, holdQueued, mergeUp, pauseOf, releaseBehind, resumeQueued, rowsFor, takeNext, type DispatchState, type Pause, type QueuedMessage } from './queue';

const queueOf = (...texts: string[]) => texts.map((text) => createQueued(text));
const texts = (queue: { text: string }[]) => queue.map((entry) => entry.text);

describe('mergeUp', () => {
  it('appends the message to the one above with a blank line and removes it', () => {
    // Arrange
    const queue = queueOf('first', 'second', 'third');

    // Act
    const merged = mergeUp(queue, 1);

    // Assert
    expect(merged).toBe(true);
    expect(texts(queue)).toEqual(['first\n\nsecond', 'third']);
  });

  it('does nothing for the first message or an index out of range', () => {
    // Arrange
    const queue = queueOf('first', 'second');

    // Act / Assert
    expect(mergeUp(queue, 0)).toBe(false);
    expect(mergeUp(queue, 2)).toBe(false);
    expect(texts(queue)).toEqual(['first', 'second']);
  });

  it('does not leave a separator when either side is empty', () => {
    // Arrange
    const emptyAbove = queueOf('', 'second');
    const emptyBelow = queueOf('first', '');

    // Act
    mergeUp(emptyAbove, 1);
    mergeUp(emptyBelow, 1);

    // Assert
    expect(texts(emptyAbove)).toEqual(['second']);
    expect(texts(emptyBelow)).toEqual(['first']);
  });

  it('gives every message a distinct id', () => {
    // Arrange / Act
    const queue = queueOf('a', 'b', 'c');

    // Assert
    expect(new Set(queue.map((entry) => entry.id)).size).toBe(3);
  });
});

describe('takeNext', () => {
  it('returns the oldest message trimmed and removes it from the queue', () => {
    // Arrange
    const queue = queueOf('  first  ', 'second');

    // Act
    const next = takeNext(queue);

    // Assert
    expect(next).toBe('first');
    expect(texts(queue)).toEqual(['second']);
  });

  it('skips messages that were edited to blank', () => {
    // Arrange
    const queue = queueOf('', '  \n ', 'third');

    // Act
    const next = takeNext(queue);

    // Assert
    expect(next).toBe('third');
    expect(queue).toEqual([]);
  });

  it('returns null when nothing is left to send', () => {
    // Arrange
    const queue = queueOf(' ');

    // Act / Assert
    expect(takeNext(queue)).toBeNull();
    expect(takeNext([])).toBeNull();
  });
});

describe('holding', () => {
  const add = (queue: QueuedMessage[], ...added: string[]) => added.forEach((text) => addQueued(queue, createQueued(text)));

  it('holds only what is queued at that time, and sends the rest in order', () => {
    const queue = queueOf('old 1', 'old 2');
    holdQueued(queue, 'stop');
    add(queue, 'new 1', 'new 2');

    expect(texts(queue)).toEqual(['new 1', 'new 2', 'old 1', 'old 2']);
    expect([takeNext(queue), takeNext(queue), takeNext(queue)]).toEqual(['new 1', 'new 2', null]);
    expect(hasSendable(queue)).toBe(false);
    expect(texts(queue)).toEqual(['old 1', 'old 2']);
  });

  it('puts every later message before what the next message of the user released', () => {
    const queue = queueOf('old 1', 'old 2');
    holdQueued(queue, 'stop');
    add(queue, 'report');
    releaseBehind(queue);
    add(queue, 'next 1');
    releaseBehind(queue);
    add(queue, 'next 2');
    expect(texts(queue)).toEqual(['report', 'next 1', 'next 2', 'old 1', 'old 2']);
    expect(queue.some((entry) => entry.held)).toBe(false);
  });

  it('puts later messages behind what Resume released', () => {
    const queue = queueOf('old');
    holdQueued(queue, 'stop');
    expect(hasEarlier(queue)).toBe(false);
    resumeQueued(queue);
    expect(hasEarlier(queue)).toBe(true);
    add(queue, 'next');
    expect(texts(queue)).toEqual(['old', 'next']);
  });

  it('does not let later messages overtake one that a released message was merged into', () => {
    const queue = queueOf('old');
    holdQueued(queue, 'stop');
    add(queue, 'first', 'second');
    releaseBehind(queue);
    mergeUp(queue, 2);
    add(queue, 'third');
    expect(texts(queue)).toEqual(['first', 'second\n\nold', 'third']);
  });

  it('puts what is held again at a second Stop in the order it would have been sent', () => {
    const queue = queueOf('old');
    holdQueued(queue, 'stop');
    releaseBehind(queue);
    add(queue, 'correction');
    holdQueued(queue, 'stop');
    add(queue, 'correction 2');
    expect(texts(queue)).toEqual(['correction 2', 'correction', 'old']);
  });

  it('keeps the first reason', () => {
    const queue = queueOf('a');
    holdQueued(queue, 'stop');
    holdQueued(queue, 'restart');
    expect(queue[0].held).toBe('stop');
  });

  it.each(['command', 'sandbox'] as const)('does not hold the messages of the app when a %s fails', (reason) => {
    const queue = [createQueued('mine'), createQueued('report', null, true)];
    holdQueued(queue, reason);
    expect(queue.map((entry) => [entry.text, entry.held])).toEqual([['report', null], ['mine', reason]]);
  });

  it('holds the messages of the app too at Stop', () => {
    const queue = [createQueued('report', null, true)];
    holdQueued(queue, 'stop');
    expect(hasSendable(queue)).toBe(false);
  });

  it.each([['stop', null], [null, 'stop']] as const)('keeps a merged message held when one of them was (%s, %s)', (above, below) => {
    const queue = [createQueued('a', above), createQueued('b', below)];
    mergeUp(queue, 1);
    expect(queue.map((entry) => [entry.held, entry.yields])).toEqual([['stop', true]]);
  });
});

describe('pauseOf', () => {
  const idle: DispatchState = { running: true, starting: false, ready: true, responded: true, moving: false, waitingForInput: false, choosingSession: false, busy: false };

  it('sends when the agent is running, ready and idle', () => {
    expect(pauseOf(idle)).toBeNull();
  });

  it.each<[Pause, Partial<DispatchState>]>([
    ['busy', { busy: true }],
    ['starting', { ready: false }],
    // Nothing has arrived from the process yet
    ['starting', { responded: false }],
    ['starting', { starting: true, running: false }],
    ['stopped', { running: false, ready: false }],
    ['moving', { moving: true }],
    ['answer', { waitingForInput: true }],
    ['answer', { waitingForInput: true, busy: true }],
    ['sessions', { choosingSession: true }],
  ])('does not send: %s %o', (pause, change) => {
    expect(pauseOf({ ...idle, ...change })).toBe(pause);
  });
});

describe('rowsFor', () => {
  it('grows with the lines but stays between 1 and 6', () => {
    expect(rowsFor('')).toBe(1);
    expect(rowsFor('a\nb\nc')).toBe(3);
    expect(rowsFor('1\n2\n3\n4\n5\n6\n7\n8')).toBe(6);
  });
});
