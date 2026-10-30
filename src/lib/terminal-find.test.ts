import { describe, expect, it } from 'vitest';
import { findKeyAction, formatFindCount, initialFindQuery, TERMINAL_FIND_HIGHLIGHT_LIMIT } from './terminal-find';

const key = (k: string, mods: Partial<{ metaKey: boolean; ctrlKey: boolean; altKey: boolean; shiftKey: boolean }> = {}) => ({
  key: k,
  metaKey: false,
  ctrlKey: false,
  altKey: false,
  shiftKey: false,
  ...mods,
});

describe('findKeyAction', () => {
  it('opens with Cmd+F on macOS and Ctrl+F elsewhere', () => {
    expect(findKeyAction(key('f', { metaKey: true }), true, false)).toBe('open');
    expect(findKeyAction(key('F', { metaKey: true }), true, true)).toBe('open');
    expect(findKeyAction(key('f', { ctrlKey: true }), false, false)).toBe('open');
  });

  it('leaves Ctrl+F to the shell on macOS (readline moves the cursor forward)', () => {
    expect(findKeyAction(key('f', { ctrlKey: true }), true, false)).toBeNull();
    expect(findKeyAction(key('f', { metaKey: true, ctrlKey: true }), true, false)).toBeNull();
    expect(findKeyAction(key('f', { metaKey: true }), false, false)).toBeNull();
  });

  it('ignores Alt and Shift+F', () => {
    expect(findKeyAction(key('f', { metaKey: true, altKey: true }), true, false)).toBeNull();
    expect(findKeyAction(key('f', { metaKey: true, shiftKey: true }), true, false)).toBeNull();
    expect(findKeyAction(key('f'), true, false)).toBeNull();
  });

  it('steps with Cmd+G / Cmd+Shift+G only while the bar is open', () => {
    expect(findKeyAction(key('g', { metaKey: true }), true, true)).toBe('next');
    expect(findKeyAction(key('G', { metaKey: true, shiftKey: true }), true, true)).toBe('previous');
    expect(findKeyAction(key('g', { metaKey: true }), true, false)).toBeNull();
  });
});

describe('formatFindCount', () => {
  it('is empty without a query', () => {
    expect(formatFindCount('', -1, 0)).toBe('');
  });

  it('shows the current match and the total', () => {
    expect(formatFindCount('abc', -1, 0)).toBe('0/0');
    expect(formatFindCount('abc', 2, 5)).toBe('3/5');
    expect(formatFindCount('abc', -1, 5)).toBe('0/5');
  });

  it('marks the total as truncated at the highlight limit', () => {
    expect(formatFindCount('a', 0, TERMINAL_FIND_HIGHLIGHT_LIMIT)).toBe(`1/${TERMINAL_FIND_HIGHLIGHT_LIMIT}+`);
    expect(formatFindCount('a', -1, TERMINAL_FIND_HIGHLIGHT_LIMIT)).toBe(`${TERMINAL_FIND_HIGHLIGHT_LIMIT}+`);
  });
});

describe('initialFindQuery', () => {
  it('takes a single-line selection only', () => {
    expect(initialFindQuery('')).toBeNull();
    expect(initialFindQuery('error')).toBe('error');
    expect(initialFindQuery('a\nb')).toBeNull();
  });
});
