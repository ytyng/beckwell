import { afterEach, describe, expect, it, vi } from 'vitest';
import {
  DRAFT_STORAGE_KEY,
  draftStorageKey,
  emptyDraftStore,
  hasDraft,
  loadDraftStore,
  MAX_CLOSED_PER_TARGET,
  newDraftId,
  parseDraftStore,
  pushClosedDraft,
  reconcileDrafts,
  saveDraftStore,
  serializeDraftStore,
  takeClosedDraft,
  withOpenDrafts,
  type DraftStore,
} from './drafts';

function storeOf(partial: Partial<DraftStore>): DraftStore {
  return { ...emptyDraftStore(), ...partial };
}

describe('hasDraft', () => {
  it('treats empty and whitespace-only input as no draft', () => {
    expect(hasDraft('')).toBe(false);
    expect(hasDraft(' \n\t')).toBe(false);
    expect(hasDraft(undefined)).toBe(false);
    expect(hasDraft(null)).toBe(false);
  });

  it('treats any visible character as a draft', () => {
    expect(hasDraft(' a ')).toBe(true);
  });
});

describe('parseDraftStore', () => {
  it('round-trips a store', () => {
    // Arrange
    const store = storeOf({ closed: { local: ['one', 'two'] }, open: [{ id: 'a', target: 'amedeo', text: 'typing' }, { id: 'b', target: 'local', text: '' }] });

    // Act
    const parsed = parseDraftStore(serializeDraftStore(store));

    // Assert
    expect(parsed).toEqual(store);
  });

  it('returns an empty store for missing, broken, or unknown-version text', () => {
    expect(parseDraftStore(null)).toEqual(emptyDraftStore());
    expect(parseDraftStore('{')).toEqual(emptyDraftStore());
    expect(parseDraftStore('[]')).toEqual(emptyDraftStore());
    expect(parseDraftStore(JSON.stringify({ version: 2, closed: { local: ['x'] }, open: [] }))).toEqual(emptyDraftStore());
    expect(parseDraftStore(JSON.stringify({ version: 1, closed: 3, open: 'x', closedIds: [1, '', 'a', 'a'] }))).toEqual(storeOf({ closedIds: ['a'] }));
  });

  it('skips entries it cannot read and keeps the rest', () => {
    // Arrange
    const text = JSON.stringify({
      version: 1,
      closed: { local: ['keep', 3, '  ', null], '': ['no target'], broken: 'not a list', empty: [' '] },
      open: [
        { id: 'a', target: 'local', text: 'keep' },
        { id: 'a', target: 'local', text: 'same id again' },
        { id: 'b', target: '', text: 'x' },
        { id: 'c', target: 'local', text: ' ' },
        { id: 'd', target: 'local', text: 7 },
        'junk',
        { target: 'local', text: 'no id' },
        { id: 'e', target: 1, text: 'x' },
      ],
    });

    // Act
    const parsed = parseDraftStore(text);

    // Assert
    expect(parsed).toEqual(
      storeOf({
        closed: { local: ['keep'] },
        open: [{ id: 'a', target: 'local', text: 'keep' }, { id: 'c', target: 'local', text: '' }, { id: 'd', target: 'local', text: '' }],
      }),
    );
  });

  it('keeps only the newest entries when a target has more than the limit', () => {
    // Arrange
    const texts = Array.from({ length: MAX_CLOSED_PER_TARGET + 3 }, (_, i) => `draft ${i}`);

    // Act
    const parsed = parseDraftStore(JSON.stringify({ version: 1, closed: { local: texts }, open: [] }));

    // Assert
    expect(parsed.closed.local).toEqual(texts.slice(3));
  });
});

describe('pushClosedDraft / takeClosedDraft', () => {
  it('returns the drafts of a target newest first, and never those of another target', () => {
    // Arrange
    let store = emptyDraftStore();
    store = pushClosedDraft(store, 'local', 'first');
    store = pushClosedDraft(store, 'amedeo', 'remote');
    store = pushClosedDraft(store, 'local', 'second');

    // Act
    const a = takeClosedDraft(store, 'local');
    const b = takeClosedDraft(a.store, 'local');
    const c = takeClosedDraft(b.store, 'local');

    // Assert
    expect([a.text, b.text, c.text]).toEqual(['second', 'first', undefined]);
    expect(c.store.closed).toEqual({ amedeo: ['remote'] });
  });

  it('does not record whitespace-only text', () => {
    expect(pushClosedDraft(emptyDraftStore(), 'local', '  \n')).toEqual(emptyDraftStore());
  });

  it('moves a repeated text to the newest position instead of duplicating it', () => {
    // Arrange
    let store = pushClosedDraft(emptyDraftStore(), 'local', 'same');
    store = pushClosedDraft(store, 'local', 'other');

    // Act
    store = pushClosedDraft(store, 'local', 'same');

    // Assert
    expect(store.closed.local).toEqual(['other', 'same']);
  });

  it('drops the oldest draft when the limit is exceeded', () => {
    // Arrange
    let store = emptyDraftStore();

    // Act
    for (let i = 0; i <= MAX_CLOSED_PER_TARGET; i++) store = pushClosedDraft(store, 'local', `draft ${i}`);

    // Assert
    expect(store.closed.local).toHaveLength(MAX_CLOSED_PER_TARGET);
    expect(store.closed.local[0]).toBe('draft 1');
  });

  it('remembers the ID of the closed tab once, newest last, only when one is given', () => {
    // Arrange
    let store = pushClosedDraft(emptyDraftStore(), 'local', 'one', 'a');
    store = pushClosedDraft(store, 'local', 'two', 'b');

    // Act
    store = pushClosedDraft(store, 'local', 'three', 'a');
    store = pushClosedDraft(store, 'local', 'four');
    const reloaded = parseDraftStore(serializeDraftStore(store));

    // Assert
    expect(store.closedIds).toEqual(['b', 'a']);
    expect(reloaded).toEqual(store);
  });

  it('does not mutate the store it was given', () => {
    // Arrange
    const store = pushClosedDraft(emptyDraftStore(), 'local', 'one');
    const before = serializeDraftStore(store);

    // Act
    pushClosedDraft(store, 'local', 'two');
    takeClosedDraft(store, 'local');

    // Assert
    expect(serializeDraftStore(store)).toBe(before);
  });

  it.each(['constructor', 'toString', '__proto__', 'hasOwnProperty'])('handles a target named %s like any other name', (name) => {
    // Arrange
    const empty = emptyDraftStore();

    // Act
    const none = takeClosedDraft(empty, name);
    const pushed = pushClosedDraft(empty, name, 'kept');
    const reloaded = parseDraftStore(serializeDraftStore(pushed));
    const taken = takeClosedDraft(reloaded, name);

    // Assert
    expect(none.text).toBeUndefined();
    expect(taken.text).toBe('kept');
    expect(serializeDraftStore(taken.store)).toBe(serializeDraftStore(empty));
    expect(({} as Record<string, unknown>).kept).toBeUndefined();
  });
});

describe('withOpenDrafts', () => {
  it('lists every tab in tab order, with an empty text for tabs without a draft, and leaves closed alone', () => {
    // Arrange
    const store = storeOf({ closed: { local: ['kept'] }, open: [{ id: 'old', target: 'old', text: 'old' }] });

    // Act
    const next = withOpenDrafts(store, [
      { id: 'a', target: 'local', text: 'a' },
      { id: 'b', target: 'local', text: ' ' },
      { id: 'c', target: 'amedeo', text: undefined },
      { id: 'd', target: 'amedeo', text: 'b' },
      { id: '', target: 'amedeo', text: 'no id' },
      { id: 'a', target: 'local', text: 'same id again' },
    ]);

    // Assert
    expect(next.open).toEqual([
      { id: 'a', target: 'local', text: 'a' },
      { id: 'b', target: 'local', text: '' },
      { id: 'c', target: 'amedeo', text: '' },
      { id: 'd', target: 'amedeo', text: 'b' },
    ]);
    expect(next.closed).toEqual({ local: ['kept'] });
  });
});

describe('reconcileDrafts', () => {
  it('moves every open draft to closed when no tab is restored (restoreTabs: false, or a crash without tabs.json)', () => {
    // Arrange
    const store = storeOf({
      closed: { local: ['older'] },
      open: [{ id: 'a', target: 'local', text: 'typing' }, { id: 'b', target: 'amedeo', text: 'remote' }, { id: 'c', target: 'local', text: '' }],
    });

    // Act
    const { drafts, store: next } = reconcileDrafts(store, []);

    // Assert
    expect(drafts).toEqual([]);
    expect(next.open).toEqual([]);
    expect(next.closed).toEqual({ local: ['older', 'typing'], amedeo: ['remote'] });
    expect(takeClosedDraft(next, 'local').text).toBe('typing');
  });

  it('keeps every open draft of one target when more tabs were open than a person would close by hand', () => {
    // Arrange
    const open = Array.from({ length: 12 }, (_, i) => ({ id: `tab-${i}`, target: 'local', text: `draft ${i}` }));

    // Act
    const { store: next } = reconcileDrafts(storeOf({ open }), []);

    // Assert
    expect(next.closed.local).toEqual(open.map((entry) => entry.text));
  });

  it('gives a restored tab the open draft with its ID, which is newer than the one in tabs.json', () => {
    // Arrange
    const store = storeOf({ open: [{ id: 'a', target: 'local', text: 'rewritten from scratch' }] });

    // Act
    const { drafts, store: next } = reconcileDrafts(store, [{ id: 'a', target: 'local', draft: 'typing' }]);

    // Assert
    expect(drafts).toEqual(['rewritten from scratch']);
    expect(next.closed).toEqual({});
    expect(next.open).toEqual([{ id: 'a', target: 'local', text: 'rewritten from scratch' }]);
  });

  it('does not bring back a draft that was sent or deleted after tabs.json was written', () => {
    // Arrange
    const store = storeOf({ open: [{ id: 'a', target: 'local', text: '' }] });

    // Act
    const { drafts, store: next } = reconcileDrafts(store, [{ id: 'a', target: 'local', draft: 'already sent' }]);

    // Assert
    expect(drafts).toEqual([undefined]);
    expect(next.closed).toEqual({});
  });

  it('matches by ID, not by text: a longer draft of another tab does not take the place of an exact one', () => {
    // Arrange
    const store = storeOf({ open: [{ id: 'b', target: 'local', text: 'fix server' }, { id: 'a', target: 'local', text: 'fix' }] });

    // Act
    const { drafts } = reconcileDrafts(store, [{ id: 'a', target: 'local', draft: 'fix' }, { id: 'b', target: 'local', draft: 'fix server' }]);

    // Assert
    expect(drafts).toEqual(['fix', 'fix server']);
  });

  it('does not put the draft of a tab that never reached tabs.json into another conversation', () => {
    // Arrange
    const store = storeOf({ open: [{ id: 'old', target: 'local', text: '' }, { id: 'new', target: 'local', text: 'typed in a new tab' }] });

    // Act
    const { drafts, store: next } = reconcileDrafts(store, [{ id: 'old', target: 'local' }]);

    // Assert
    expect(drafts).toEqual([undefined]);
    expect(next.closed).toEqual({ local: ['typed in a new tab'] });
  });

  it('ignores an open draft whose ID matches but whose target does not', () => {
    // Arrange
    const store = storeOf({ open: [{ id: 'a', target: 'amedeo', text: 'for the server' }] });

    // Act
    const { drafts, store: next } = reconcileDrafts(store, [{ id: 'a', target: 'local', draft: 'local one' }]);

    // Assert
    expect(drafts).toEqual(['local one']);
    expect(next.closed).toEqual({ amedeo: ['for the server'] });
  });

  it('keeps the draft from tabs.json when the open list does not know the tab (tabs.json from an older version)', () => {
    // Arrange / Act
    const { drafts, store: next } = reconcileDrafts(emptyDraftStore(), [{ id: 'a', target: 'local', draft: 'from tabs.json' }, { id: 'b', target: 'local', draft: '  ' }]);

    // Assert
    expect(drafts).toEqual(['from tabs.json', undefined]);
    expect(next.open).toEqual([{ id: 'a', target: 'local', text: 'from tabs.json' }, { id: 'b', target: 'local', text: '' }]);
  });

  it('does not bring back the older draft of a tab that was closed just before tabs.json was rewritten', () => {
    // Arrange: tabs.json still lists the tab with what it held a moment before it was closed
    const closed = pushClosedDraft(storeOf({ open: [] }), 'local', 'edited, then closed', 'a');

    // Act
    const { drafts, store: next } = reconcileDrafts(closed, [{ id: 'a', target: 'local', draft: 'edited' }, { id: 'b', target: 'local', draft: 'edited, then closed' }]);

    // Assert: the closed tab gets nothing; another tab that happens to hold the same text keeps its own draft
    expect(drafts).toEqual([undefined, 'edited, then closed']);
    expect(next.closed).toEqual({ local: ['edited, then closed'] });
    expect(next.closedIds).toEqual([]);
  });

  it('uses each open draft at most once when tabs.json repeats an ID', () => {
    // Arrange
    const store = storeOf({ open: [{ id: 'a', target: 'local', text: 'same' }] });

    // Act
    const { drafts, store: next } = reconcileDrafts(store, [{ id: 'a', target: 'local' }, { id: 'a', target: 'local' }]);

    // Assert
    expect(drafts).toEqual(['same', undefined]);
    expect(next.closed).toEqual({});
    expect(next.open).toEqual([{ id: 'a', target: 'local', text: 'same' }]);
  });
});

describe('draftStorageKey', () => {
  it('separates the records of different config files', () => {
    expect(draftStorageKey('/a/config.yaml')).not.toBe(draftStorageKey('/b/config.yaml'));
    expect(draftStorageKey('/a/config.yaml')).toContain(DRAFT_STORAGE_KEY);
  });

  it('falls back to the shared key when the path is unknown', () => {
    expect(draftStorageKey(null)).toBe(DRAFT_STORAGE_KEY);
    expect(draftStorageKey('')).toBe(DRAFT_STORAGE_KEY);
  });
});

describe('loadDraftStore / saveDraftStore', () => {
  function memoryStorage(initial: Record<string, string> = {}) {
    const data = { ...initial };
    return {
      data,
      getItem: (key: string) => data[key] ?? null,
      setItem: (key: string, value: string) => {
        data[key] = value;
      },
    };
  }

  it('saves under the given key and loads the same store back', () => {
    // Arrange
    const storage = memoryStorage();
    const store = pushClosedDraft(emptyDraftStore(), 'local', 'kept');
    const key = draftStorageKey('/a/config.yaml');

    // Act
    const saved = saveDraftStore(storage, store, key);

    // Assert
    expect(saved).toBe(true);
    expect(Object.keys(storage.data)).toEqual([key]);
    expect(loadDraftStore(storage, key)).toEqual(store);
    expect(loadDraftStore(storage, draftStorageKey('/b/config.yaml'))).toEqual(emptyDraftStore());
  });

  it('works without storage: loads an empty store and reports that nothing was saved', () => {
    expect(loadDraftStore(undefined)).toEqual(emptyDraftStore());
    expect(saveDraftStore(undefined, emptyDraftStore())).toBe(false);
  });

  it('does not throw when the storage throws, and reports that nothing was saved', () => {
    // Arrange
    const storage = {
      getItem: () => {
        throw new Error('denied');
      },
      setItem: () => {
        throw new Error('quota');
      },
    };

    // Act / Assert
    expect(loadDraftStore(storage)).toEqual(emptyDraftStore());
    expect(saveDraftStore(storage, emptyDraftStore())).toBe(false);
  });
});

describe('newDraftId', () => {
  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it('returns a different non-empty ID each time', () => {
    // Arrange / Act
    const ids = new Set(Array.from({ length: 50 }, () => newDraftId()));

    // Assert
    expect(ids.size).toBe(50);
    expect([...ids].every((id) => id.length > 0)).toBe(true);
  });

  it('still returns distinct IDs where randomUUID is missing (a page that is not a secure context)', () => {
    // Arrange
    vi.stubGlobal('crypto', {});

    // Act
    const ids = new Set(Array.from({ length: 50 }, () => newDraftId()));

    // Assert
    expect(ids.size).toBe(50);
  });
});
