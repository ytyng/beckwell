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
