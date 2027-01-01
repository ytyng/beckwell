// Filtering of the list of sessions to resume
import type { SessionSummary } from '$ai-chat/types.ts';
import type { SavedSessionSummaries } from './session-summaries';

// byId means it matched by session ID rather than by title (the list highlights the ID to show why it stayed regardless of the title)
export type SessionMatch = { session: SessionSummary; byId: boolean };

export const UUID = /[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}/;

// Ignore full-width vs half-width and upper vs lower case
function fold(text: string): string {
  return text.normalize('NFKC').toLowerCase();
}

// Return the sessions that satisfy every space-separated word, in their original order. A word must appear somewhere in the title (the record's title, the remembered tab name and summary)
// or match the start of the ID.
// The ID is not matched by substring because, when searching titles with a word made only of hex characters (add, bad, dead, etc.),
// unrelated sessions would match somewhere in the middle of their ID
export function filterSessions(sessions: SessionSummary[], query: string, saved: SavedSessionSummaries = new Map()): SessionMatch[] {
  const folded = fold(query);
  // If a complete ID is contained, ignore the other characters (so pasting `claude --resume <ID>` or the path of a record file still selects it)
  const uuid = folded.match(UUID)?.[0];
  if (uuid) {
    return sessions.filter((session) => session.id.toLowerCase() === uuid).map((session) => ({ session, byId: true }));
  }
  const terms = folded.split(/\s+/).filter(Boolean);
  const matches: SessionMatch[] = [];
  for (const session of sessions) {
    const entry = saved.get(session.id);
    // Join with newlines (words contain no whitespace, so a match cannot span the title and the summary)
    const title = fold([session.title, entry?.title ?? '', entry?.summary ?? ''].join('\n'));
    const id = session.id.toLowerCase();
    let byId = false;
    const matched = terms.every((term) => {
      if (title.includes(term)) return true;
      if (!id.startsWith(term)) return false;
      byId = true;
      return true;
    });
    if (matched) matches.push({ session, byId });
  }
  return matches;
}
