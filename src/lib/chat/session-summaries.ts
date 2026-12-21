// Tab names and summaries (tab-summary.ts) remembered per session ID. Rust's session_summaries.rs
// reads and writes them in session-summaries.json. Shown instead of the record's title in the list of sessions to resume
export type SavedSessionSummary = { title: string; summary: string; updatedAt: number };
export type SavedSessionSummaries = ReadonlyMap<string, SavedSessionSummary>;

// The result of session_summaries_load. The keys are IDs chosen by the connection target, so build a Map instead of indexing the object
export function toSavedSessionSummaries(record: Record<string, SavedSessionSummary> | null | undefined): Map<string, SavedSessionSummary> {
  return new Map(Object.entries(record ?? {}));
}

// A new Map with one entry replaced (put back into the page's $state.raw to redraw the list). If the name is empty, keep the previous name (same as Rust).
// With replaceTitle, an empty name is written as-is (when the user removed the name given to the tab; CYBERNEURA-DEV-1512).
// Remove the entry when both the name and the summary are empty (same as replaceTitle in Rust's session_summary_save)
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

// Overlay what was remembered before the load arrived onto the record loaded at launch (the remembered side is newer). If the remembered name is empty,
// keep the loaded name: a tab that specified only the summary saves with an empty name and Rust keeps the previous name, so this matches the file's contents
export function mergeLoadedSessionSummaries(loaded: SavedSessionSummaries, remembered: SavedSessionSummaries): Map<string, SavedSessionSummary> {
  const merged = new Map(loaded);
  for (const [id, entry] of remembered) merged.set(id, entry.title ? entry : { ...entry, title: loaded.get(id)?.title ?? '' });
  return merged;
}

// Of the name and summary made by the LLM, replace each one the user specified (the name given to the tab, --title / --summary on the command line)
// with the user's value. A tab the user specified also shows that name and summary in the list of sessions to resume
export function preferUserNaming<T extends { title?: string; summary: string }>(result: T, user: { userTitle?: string; userSummary?: string }): T {
  return { ...result, title: user.userTitle ?? result.title, summary: user.userSummary ?? result.summary };
}
