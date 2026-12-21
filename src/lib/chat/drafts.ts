// A record of text half-written in a chat tab's input field (drafts), so it is not lost before it is sent.
//
// tabs.json (tab-state.ts) also holds the drafts of open tabs, but that is for "reopening tabs":
// it goes away when a tab is closed, and is not even written with restoreTabs: false. This holds two things:
//
// - closed: the text of tabs closed while keeping their draft (per connection target). Put back into the input field of the next chat tab opened on that target
//           (newest first)
// - open:   the drafts of the chat tabs open now (with a per-tab ID; included even when empty). To avoid losing them on a crash,
//           written on every change; on the next launch, put back into the tab with the same ID (reconcileDrafts), or moved to closed if there is no such tab
// - closedIds: IDs of tabs closed after moving their draft to closed. If the app crashes before tabs.json is rewritten, the closed tab
//           is still in tabs.json with its old draft, so remember them so the draft is not put back into that tab on the next launch
//
// Stored in the WebView's localStorage (same as tab-spec.ts's last selection). SvelteKit's snapshot is a mechanism for page navigation
// stored in sessionStorage; it does not survive an app restart and cannot be kept per tab (state inside the page), so it is not used.
// This module depends on neither Tauri nor the DOM (storage is passed in as an argument)

export const DRAFT_STORE_VERSION = 1;
export const DRAFT_STORAGE_KEY = 'beckwell:chat-drafts';
// Limit of closed entries per connection target. Beyond it, the oldest are dropped
export const MAX_CLOSED_PER_TARGET = 30;
// Limit of closedIds. It is emptied on the next launch, so it only needs room for the tabs closed during one launch
export const MAX_CLOSED_IDS = 200;

// id is the per-tab draft ID (the same as draftId in tabs.json). text may be empty
// (a tab after sending or clearing. Recording that it is empty keeps the old draft left in tabs.json from being put back)
export type OpenDraft = { id: string; target: string; text: string };
export type DraftStore = {
  version: typeof DRAFT_STORE_VERSION;
  // Connection target name → drafts, oldest first. The last one is from the most recently closed tab.
  // Target names are chosen by the user, so read through closedOf (so a name like `constructor` does not pick up something inherited)
  closed: Record<string, string[]>;
  // In tab order
  open: OpenDraft[];
  // Oldest first
  closedIds: string[];
};

type StorageLike = Pick<Storage, 'getItem' | 'setItem'>;

export function emptyDraftStore(): DraftStore {
  return { version: DRAFT_STORE_VERSION, closed: {}, open: [], closedIds: [] };
}

// Key to keep records separate per config file. Target names are unique only within a config file, so
// do not mix with launches that read another config through BECKWELL_CONFIG (do not show a draft for a different server with the same name)
export function draftStorageKey(configPath: string | null | undefined): string {
  return configPath ? `${DRAFT_STORAGE_KEY}:${configPath}` : DRAFT_STORAGE_KEY;
}

// Per-tab draft ID. randomUUID is only available in a secure context, so fall back to time and random numbers when it is missing
// (it only has to be unique within the same record)
export function newDraftId(): string {
  const uuid = globalThis.crypto?.randomUUID?.();
  return uuid ?? `${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 12)}`;
}

// Input that is only whitespace is not treated as a draft (not confirmed on close and not recorded)
export function hasDraft(text: unknown): text is string {
  return typeof text === 'string' && text.trim() !== '';
}

function closedOf(store: DraftStore, target: string): string[] {
  return Object.hasOwn(store.closed, target) ? store.closed[target] : [];
}

// Replace one connection target in closed (remove the entry if empty). To hold it as an own property even for a name like `__proto__`,
// rebuild with fromEntries instead of assigning
function withClosed(store: DraftStore, target: string, texts: string[]): DraftStore {
  const entries = Object.entries(store.closed).filter(([name]) => name !== target);
  if (texts.length > 0) entries.push([target, texts]);
  return { ...store, closed: Object.fromEntries(entries) };
}

// Read the saved string. Empty if missing, broken or of an unknown version. Unreadable entries are skipped
export function parseDraftStore(text: string | null | undefined): DraftStore {
  let store = emptyDraftStore();
  if (!text) return store;
  let parsed: unknown;
  try {
    parsed = JSON.parse(text);
  } catch {
    return store;
  }
  if (!parsed || typeof parsed !== 'object') return store;
  const raw = parsed as Record<string, unknown>;
  if (raw.version !== DRAFT_STORE_VERSION) return store;
  if (raw.closed && typeof raw.closed === 'object' && !Array.isArray(raw.closed)) {
    for (const [target, texts] of Object.entries(raw.closed as Record<string, unknown>)) {
      if (target === '' || !Array.isArray(texts)) continue;
      store = withClosed(store, target, texts.filter(hasDraft).slice(-MAX_CLOSED_PER_TARGET));
    }
  }
  if (Array.isArray(raw.open)) {
    const seen = new Set<string>();
    for (const entry of raw.open) {
      if (!entry || typeof entry !== 'object') continue;
      const { id, target, text } = entry as Record<string, unknown>;
      if (typeof id !== 'string' || id === '' || seen.has(id) || typeof target !== 'string' || target === '') continue;
      seen.add(id);
      store.open.push({ id, target, text: hasDraft(text) ? text : '' });
    }
  }
  if (Array.isArray(raw.closedIds)) {
    store.closedIds = [...new Set(raw.closedIds.filter((id): id is string => typeof id === 'string' && id !== ''))].slice(-MAX_CLOSED_IDS);
  }
  return store;
}

export function serializeDraftStore(store: DraftStore): string {
  return JSON.stringify(store);
}

// Add the draft of a closed tab. If the same text is already there, just move it to the end (newest) without adding another.
// id is that tab's draft ID (remembered as a closed tab; not passed when reconcileDrafts moves open to closed)
export function pushClosedDraft(store: DraftStore, target: string, text: string, id?: string): DraftStore {
  if (target === '' || !hasDraft(text)) return store;
  const rest = closedOf(store, target).filter((t) => t !== text);
  const next = withClosed(store, target, [...rest, text].slice(-MAX_CLOSED_PER_TARGET));
  if (!id) return next;
  return { ...next, closedIds: [...next.closedIds.filter((closed) => closed !== id), id].slice(-MAX_CLOSED_IDS) };
}

// Take out the draft of the most recently closed tab for that connection target (what is taken is removed from the record)
export function takeClosedDraft(store: DraftStore, target: string): { text: string | undefined; store: DraftStore } {
  const texts = closedOf(store, target);
  if (texts.length === 0) return { text: undefined, store };
  return { text: texts[texts.length - 1], store: withClosed(store, target, texts.slice(0, -1)) };
}

// Replace the drafts of the chat tabs open now. Tabs without a draft are included with empty text
export function withOpenDrafts(store: DraftStore, tabs: { id: string; target: string; text: string | null | undefined }[]): DraftStore {
  const open: OpenDraft[] = [];
  const seen = new Set<string>();
  for (const { id, target, text } of tabs) {
    if (id === '' || target === '' || seen.has(id)) continue;
    seen.add(id);
    open.push({ id, target, text: hasDraft(text) ? text : '' });
  }
  return { ...store, open };
}

// At launch, clean up open from the previous launch.
//
// restored is the ID, connection target and tabs.json draft of each chat tab about to be reopened (in tabs.json order).
// The returned drafts are the text to put into each of those tabs' input fields:
//
// - If there is an open entry with the same ID, its text (no draft if empty). tabs.json is written 1–5 seconds late, so open is
//   newer, and after a crash right after sending or clearing, the old draft left in tabs.json is not put back
// - A tab whose ID is in closedIds gets no draft: it is a tab that crashed right after its draft was moved to closed and it was closed,
//   before tabs.json was rewritten, and the text remains on the closed side (do not put back tabs.json's old draft; do not show it in both places)
// - Otherwise, the draft from tabs.json (a tabs.json from before this mechanism, or a launch that could not use localStorage)
//
// open entries that match no tab (restoreTabs: false, a target removed from the config, a new tab that crashed before being written to tabs.json)
// and have text are moved to closed, and shown in the next chat tab opened on that target. They are not matched by text and put into another tab
// (a draft is never shown in a different conversation). The open of the returned store has been replaced with the reopened tabs' entries
// (so they can be restored again on the next launch even after a crash before the tabs exist). closedIds is emptied (tabs.json is rewritten with the current tabs after this)
export function reconcileDrafts(store: DraftStore, restored: { id: string; target: string; draft?: string }[]): { drafts: (string | undefined)[]; store: DraftStore } {
  const used = new Set<string>();
  const drafts = restored.map((tab) => {
    const entry = used.has(tab.id) ? undefined : store.open.find((e) => e.id === tab.id && e.target === tab.target);
    if (entry) {
      used.add(entry.id);
      return hasDraft(entry.text) ? entry.text : undefined;
    }
    if (store.closedIds.includes(tab.id) || !hasDraft(tab.draft)) return undefined;
    return tab.draft;
  });

  let next = withOpenDrafts({ ...store, closedIds: [] }, restored.map((tab, index) => ({ id: tab.id, target: tab.target, text: drafts[index] })));
  for (const entry of store.open) {
    if (!used.has(entry.id)) next = pushClosedDraft(next, entry.target, entry.text);
  }
  return { drafts, store: next };
}

// When localStorage cannot be used (disabled, over quota), just don't record and keep working
export function loadDraftStore(storage: StorageLike | undefined, key: string = DRAFT_STORAGE_KEY): DraftStore {
  try {
    return parseDraftStore(storage?.getItem(key));
  } catch {
    return emptyDraftStore();
  }
}

// Returns whether it was written (when it was not, the confirmation before closing says the draft "could not be kept")
export function saveDraftStore(storage: StorageLike | undefined, store: DraftStore, key: string = DRAFT_STORAGE_KEY): boolean {
  if (!storage) return false;
  try {
    storage.setItem(key, serializeDraftStore(store));
    return true;
  } catch {
    return false;
  }
}
