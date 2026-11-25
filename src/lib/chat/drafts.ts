// チャットタブの入力欄に書きかけた文字 (下書き) を、送る前に失わないための記録。
//
// tabs.json (tab-state.ts) も開いているタブの下書きを持つが、それは「タブを開き直す」ためのもので、
// タブを閉じれば消え、restoreTabs: false なら書かれもしない。ここは 2 つを持つ:
//
// - closed: 下書きを残したまま閉じたタブの文字 (接続先ごと)。その接続先で次に開くチャットタブの入力欄に戻す
//           (新しいものから)
// - open:   今開いているチャットタブの下書き (タブごとの ID 付き。空でも載せる)。落ちた時に失わないために
//           変わるたびに書き、次の起動で、同じ ID のタブに戻すか (reconcileDrafts)、戻す先が無ければ closed へ回す
// - closedIds: 下書きを closed へ移して閉じたタブの ID。tabs.json が書き直される前に落ちると、閉じたタブが
//           tabs.json に古い下書きごと残っているので、次の起動でそのタブに下書きを戻さないために覚える
//
// 置き場所は WebView の localStorage (tab-spec.ts の前回の選択と同じ)。SvelteKit の snapshot は sessionStorage に
// 置くページ遷移用の仕組みで、アプリを起動し直すと残らず、タブ (ページの中の状態) ごとにも持てないので使わない。
// ここは Tauri にも DOM にも依存させない (storage は引数で受ける)

export const DRAFT_STORE_VERSION = 1;
export const DRAFT_STORAGE_KEY = 'beckwell:chat-drafts';
// 接続先 1 つぶんの closed の上限。超えたら古いものから捨てる
export const MAX_CLOSED_PER_TARGET = 30;
// closedIds の上限。次の起動で空にするので、1 回の起動の間に閉じたタブの数だけあればよい
export const MAX_CLOSED_IDS = 200;

// id はタブごとの下書きの ID (tabs.json の draftId と同じもの)。text は空のこともある
// (送った後・消した後のタブ。tabs.json に残った古い下書きを戻さないために、空であることを記録する)
export type OpenDraft = { id: string; target: string; text: string };
export type DraftStore = {
  version: typeof DRAFT_STORE_VERSION;
  // 接続先の名前 → 古い順の下書き。末尾が最後に閉じたタブのもの。
  // 接続先の名前は利用者が付けるので、読む時は closedOf を通す (`constructor` のような名前で継承したものを拾わない)
  closed: Record<string, string[]>;
  // タブの並び順
  open: OpenDraft[];
  // 古い順
  closedIds: string[];
};

type StorageLike = Pick<Storage, 'getItem' | 'setItem'>;

export function emptyDraftStore(): DraftStore {
  return { version: DRAFT_STORE_VERSION, closed: {}, open: [], closedIds: [] };
}

// 設定ファイルごとに記録を分けるためのキー。接続先の名前は設定ファイルの中でだけ一意なので、
// BECKWELL_CONFIG で別の設定を読ませた起動と混ぜない (同じ名前の別のサーバーに下書きを出さない)
export function draftStorageKey(configPath: string | null | undefined): string {
  return configPath ? `${DRAFT_STORAGE_KEY}:${configPath}` : DRAFT_STORAGE_KEY;
}

// タブごとの下書きの ID。randomUUID は secure context でしか使えないので、無い時は時刻と乱数で作る
// (同じ記録の中で重ならなければよい)
export function newDraftId(): string {
  const uuid = globalThis.crypto?.randomUUID?.();
  return uuid ?? `${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 12)}`;
}

// 空白だけの入力は下書きとして扱わない (閉じる時に確かめないし、記録もしない)
export function hasDraft(text: unknown): text is string {
  return typeof text === 'string' && text.trim() !== '';
}

function closedOf(store: DraftStore, target: string): string[] {
  return Object.hasOwn(store.closed, target) ? store.closed[target] : [];
}

// closed の 1 つの接続先を差し替える (空なら項目ごと消す)。`__proto__` のような名前でも自分のプロパティとして持つよう、
// 代入ではなく fromEntries で作り直す
function withClosed(store: DraftStore, target: string, texts: string[]): DraftStore {
  const entries = Object.entries(store.closed).filter(([name]) => name !== target);
  if (texts.length > 0) entries.push([target, texts]);
  return { ...store, closed: Object.fromEntries(entries) };
}

// 保存した文字列を読む。無い・壊れている・知らない版なら空。読めない項目は飛ばす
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

// 閉じたタブの下書きを足す。同じ文字が既にあれば末尾 (最新) へ移すだけで、増やさない。
// id はそのタブの下書きの ID (閉じたタブとして覚える。reconcileDrafts が open を closed へ回す時は渡さない)
export function pushClosedDraft(store: DraftStore, target: string, text: string, id?: string): DraftStore {
  if (target === '' || !hasDraft(text)) return store;
  const rest = closedOf(store, target).filter((t) => t !== text);
  const next = withClosed(store, target, [...rest, text].slice(-MAX_CLOSED_PER_TARGET));
  if (!id) return next;
  return { ...next, closedIds: [...next.closedIds.filter((closed) => closed !== id), id].slice(-MAX_CLOSED_IDS) };
}

// その接続先の、最後に閉じたタブの下書きを取り出す (取り出したものは記録から消える)
export function takeClosedDraft(store: DraftStore, target: string): { text: string | undefined; store: DraftStore } {
  const texts = closedOf(store, target);
  if (texts.length === 0) return { text: undefined, store };
  return { text: texts[texts.length - 1], store: withClosed(store, target, texts.slice(0, -1)) };
}

// 今開いているチャットタブの下書きを差し替える。下書きの無いタブも、空の文字で載せる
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

// 起動時に、前回の起動の open を片付ける。
//
// restored は、これから開き直すチャットタブ (tabs.json の並び順) の ID・接続先・tabs.json にあった下書き。
// 返す drafts は、その各タブの入力欄に入れる文字:
//
// - 同じ ID の open があれば、その文字 (空なら下書きなし)。tabs.json は 1〜5 秒遅れて書かれるので open の方が
//   新しく、送った後・消した後に落ちた時に、tabs.json に残った古い下書きを戻さない
// - closedIds にある ID のタブは下書きなし: 下書きを closed へ移して閉じた直後、tabs.json が書き直される前に
//   落ちたタブで、文字は closed の側に残っている (tabs.json の古い下書きを戻さない。両方に出さない)
// - どちらでもなければ tabs.json の下書き (この仕組みが入る前の tabs.json、localStorage を使えなかった起動)
//
// どのタブにも対応しない open (restoreTabs: false、設定から消えた接続先、tabs.json に書かれる前に落ちた新しいタブ) で
// 文字のあるものは closed へ回し、その接続先で次に開くチャットタブに出す。文字で突き合わせて別のタブへ入れることは
// しない (別の会話に下書きを出さない)。返す store の open は、開き直すタブのものに差し替えてある
// (タブができるまでの間に落ちても、次の起動でもう一度戻せる)。closedIds は空にする (tabs.json はこの後、今のタブで書き直される)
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

// localStorage を使えない時 (無効・容量超過) は、記録しないだけで動き続ける
export function loadDraftStore(storage: StorageLike | undefined, key: string = DRAFT_STORAGE_KEY): DraftStore {
  try {
    return parseDraftStore(storage?.getItem(key));
  } catch {
    return emptyDraftStore();
  }
}

// 書けたかを返す (書けなかった時、閉じる前の確認は「残せなかった」ことを知らせる)
export function saveDraftStore(storage: StorageLike | undefined, store: DraftStore, key: string = DRAFT_STORAGE_KEY): boolean {
  if (!storage) return false;
  try {
    storage.setItem(key, serializeDraftStore(store));
    return true;
  } catch {
    return false;
  }
}
