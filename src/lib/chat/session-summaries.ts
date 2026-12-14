// タブ名と要約 (tab-summary.ts) を、セッション ID ごとに覚えたもの。Rust の session_summaries.rs が
// session-summaries.json に読み書きする。続きから始めるセッションの一覧で、記録の題の代わりに出す
export type SavedSessionSummary = { title: string; summary: string; updatedAt: number };
export type SavedSessionSummaries = ReadonlyMap<string, SavedSessionSummary>;

// session_summaries_load の結果。キーは接続先が付けた ID なので、オブジェクトのまま引かずに Map にする
export function toSavedSessionSummaries(record: Record<string, SavedSessionSummary> | null | undefined): Map<string, SavedSessionSummary> {
  return new Map(Object.entries(record ?? {}));
}

// 1 件を差し替えた新しい Map (ページの $state.raw に入れ直して一覧を描き直す)。名前が空なら前の名前を残す (Rust と同じ)。
// replaceTitle は、空の名前でもそのまま書く (利用者がタブに付けた名前を外した時。CYBERNEURA-DEV-1512)。
// 名前も要約も空になったら消す (Rust の session_summary_save の replaceTitle と同じ)
export function withSavedSessionSummary(
  summaries: SavedSessionSummaries,
  id: string,
  result: { title?: string; summary: string },
  now: number,
  replaceTitle = false,
): Map<string, SavedSessionSummary> {
  const next = new Map(summaries);
  const title = replaceTitle ? (result.title?.trim() ?? '') : result.title?.trim() || summaries.get(id)?.title || '';
  const summary = result.summary.trim();
  if (!title && !summary) {
    if (replaceTitle) next.delete(id);
    return replaceTitle ? next : new Map(summaries);
  }
  next.set(id, { title, summary, updatedAt: now });
  return next;
}

// 起動時に読み込んだ記録に、読み込みが届く前に覚えたものを重ねる (覚えた側が新しい)。覚えた側の名前が空なら
// 読み込んだ名前を残す: 要約だけを指定したタブは空の名前で保存し、Rust は前の名前を残すので、ファイルの中身と揃える
export function mergeLoadedSessionSummaries(loaded: SavedSessionSummaries, remembered: SavedSessionSummaries): Map<string, SavedSessionSummary> {
  const merged = new Map(loaded);
  for (const [id, entry] of remembered) merged.set(id, entry.title ? entry : { ...entry, title: loaded.get(id)?.title ?? '' });
  return merged;
}

// LLM が作った名前と要約のうち、利用者が指定したもの (タブに付けた名前、コマンドラインの --title / --summary) がある方を
// それに替える。利用者が指定したタブは、続きから始めるセッションの一覧にもその名前と要約を出す
export function preferUserNaming<T extends { title?: string; summary: string }>(result: T, user: { userTitle?: string; userSummary?: string }): T {
  return { ...result, title: user.userTitle ?? result.title, summary: user.userSummary ?? result.summary };
}
