import { describe, expect, it } from 'vitest';
import { mergeLoadedSessionSummaries, preferUserNaming, toSavedSessionSummaries, withSavedSessionSummary } from './session-summaries';

describe('session summaries', () => {
  it('reads the loaded record into a map, including keys that are names of Object properties', () => {
    // Arrange
    const record = JSON.parse('{"a":{"title":"t","summary":"s","updatedAt":1},"constructor":{"title":"c","summary":"","updatedAt":2}}');

    // Act
    const map = toSavedSessionSummaries(record);

    // Assert
    expect(map.get('a')).toEqual({ title: 't', summary: 's', updatedAt: 1 });
    expect(map.get('constructor')?.title).toBe('c');
    expect(map.get('toString')).toBeUndefined();
    expect(toSavedSessionSummaries(null).size).toBe(0);
  });

  it('replaces one entry in a new map and keeps the previous name when none is given', () => {
    // Arrange
    const before = toSavedSessionSummaries({ a: { title: '名前', summary: 'old', updatedAt: 1 }, b: { title: 'b', summary: 'b', updatedAt: 1 } });

    // Act
    const after = withSavedSessionSummary(before, 'a', { summary: ' new ' }, 9);

    // Assert
    expect(after).not.toBe(before);
    expect(after.get('a')).toEqual({ title: '名前', summary: 'new', updatedAt: 9 });
    expect(after.get('b')).toEqual(before.get('b'));
    expect(before.get('a')?.summary).toBe('old');
  });

  it('can clear the name, and drops the entry when nothing is left (CYBERNEURA-DEV-1512)', () => {
    // Arrange
    const before = toSavedSessionSummaries({ a: { title: '名前', summary: 's', updatedAt: 1 }, b: { title: 'b', summary: '', updatedAt: 1 } });

    // Act
    const cleared = withSavedSessionSummary(before, 'a', { title: '', summary: 's' }, 9, true);
    const dropped = withSavedSessionSummary(before, 'b', { title: '', summary: '' }, 9, true);

    // Assert
    expect(cleared.get('a')).toEqual({ title: '', summary: 's', updatedAt: 9 });
    expect(dropped.has('b')).toBe(false);
    expect(before.get('b')?.title).toBe('b');
  });
});

describe('preferUserNaming', () => {
  it('keeps the name and the summary the user gave over the generated ones', () => {
    // Arrange
    const generated = { title: 'Auto', summary: 'Generated', key: 'session-1' };

    // Act
    const both = preferUserNaming(generated, { userTitle: 'Mine', userSummary: 'Given' });
    const summaryOnly = preferUserNaming(generated, { userSummary: 'Given' });
    const neither = preferUserNaming(generated, {});

    // Assert: the side not specified keeps the LLM's value, and the other items (key) are unchanged
    expect(both).toEqual({ title: 'Mine', summary: 'Given', key: 'session-1' });
    expect(summaryOnly).toEqual({ title: 'Auto', summary: 'Given', key: 'session-1' });
    expect(neither).toEqual(generated);
  });
});

describe('mergeLoadedSessionSummaries', () => {
  it('keeps the loaded name when a summary was saved without a name before the load arrived', () => {
    // Arrange: a tab that specified only the summary saved with an empty name before the load arrived
    const remembered = withSavedSessionSummary(new Map(), 'a', { title: '', summary: 'Given' }, 9);
    const loaded = toSavedSessionSummaries({ a: { title: 'Auto', summary: 'old', updatedAt: 1 }, b: { title: 'b', summary: 'b', updatedAt: 1 } });

    // Act
    const merged = mergeLoadedSessionSummaries(loaded, remembered);

    // Assert: same result as saving after the load
    expect(merged.get('a')).toEqual(withSavedSessionSummary(loaded, 'a', { title: '', summary: 'Given' }, 9).get('a'));
    expect(merged.get('a')).toEqual({ title: 'Auto', summary: 'Given', updatedAt: 9 });
    expect(merged.get('b')).toEqual(loaded.get('b'));
  });

  it('prefers what was saved before the load arrived', () => {
    // Arrange
    const remembered = toSavedSessionSummaries({ a: { title: 'Mine', summary: 'new', updatedAt: 9 } });
    const loaded = toSavedSessionSummaries({ a: { title: 'Auto', summary: 'old', updatedAt: 1 } });

    // Act
    const merged = mergeLoadedSessionSummaries(loaded, remembered);

    // Assert
    expect(merged.get('a')).toEqual({ title: 'Mine', summary: 'new', updatedAt: 9 });
  });
});
