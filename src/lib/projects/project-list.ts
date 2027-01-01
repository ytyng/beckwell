// The list a project tab shows before its conversation starts: the projects (from their records, so the same for every agent),
// together with the sessions of this tab's agent that belong to no project
import type { SessionSummary } from '$ai-chat/types.ts';
import type { SavedSessionSummaries } from '$lib/chat/session-summaries';
import { UUID } from '$lib/chat/session-filter';
import { isChatAgent, type ChatAgent } from '$lib/tab-spec';

/** project_list. sessions: oldest first */
export type ProjectEntry = { project: string; title: string; status: string; updatedAt: string; sessions: { agent: string; sessionId: string }[] };

export type RowSession = { agent: ChatAgent; sessionId: string; title: string };
export type ProjectRow = {
  key: string;
  // null: a session outside the projects
  project: string | null;
  title: string;
  summary: string;
  done: boolean;
  // Seconds. null when unknown
  updatedAt: number | null;
  // Latest first
  sessions: RowSession[];
};

/** The last changed first. sessions are the past sessions the agent of this tab listed */
export function projectRows(projects: ProjectEntry[], sessions: SessionSummary[], saved: SavedSessionSummaries, agent: ChatAgent): ProjectRow[] {
  const known = new Map(sessions.map((session) => [session.id, session]));
  const inProject = new Set<string>();
  const nameOf = (id: string) => saved.get(id)?.title || known.get(id)?.title || '';
  const rows = projects.map((entry): ProjectRow => {
    const used = entry.sessions.flatMap(({ agent, sessionId }) => (isChatAgent(agent) ? [{ agent, sessionId, title: nameOf(sessionId) }] : [])).reverse();
    for (const { sessionId } of used) inProject.add(sessionId);
    // A conversation can have gone on after the last change of the record
    const times = [Date.parse(entry.updatedAt) / 1000, ...used.map(({ sessionId }) => known.get(sessionId)?.updatedAt ?? NaN)].filter(Number.isFinite);
    return {
      key: `project:${entry.project}`,
      project: entry.project,
      title: entry.title || entry.project,
      summary: used.map(({ sessionId }) => saved.get(sessionId)?.summary).find(Boolean) ?? '',
      done: entry.status === 'done',
      updatedAt: times.length > 0 ? Math.max(...times) : null,
      sessions: used,
    };
  });
  for (const session of sessions) {
    if (inProject.has(session.id)) continue;
    const title = nameOf(session.id);
    rows.push({ key: `session:${session.id}`, project: null, title, summary: saved.get(session.id)?.summary ?? '', done: false, updatedAt: session.updatedAt, sessions: [{ agent, sessionId: session.id, title }] });
  }
  return rows.sort((a, b) => (b.updatedAt ?? 0) - (a.updatedAt ?? 0));
}

const fold = (text: string) => text.normalize('NFKC').toLowerCase();

/** The rows that have every word: in the titles, the folder name or the summary, or at the start of a session ID.
 *  The sessions a word was found in come first, because the first one is the one a row opens */
export function filterRows(rows: ProjectRow[], query: string): ProjectRow[] {
  const folded = fold(query);
  const words = folded.split(/\s+/).filter(Boolean);
  const withFirst = (row: ProjectRow, found: RowSession[]) => (found.length > 0 ? { ...row, sessions: [...found, ...row.sessions.filter((session) => !found.includes(session))] } : row);
  // With a whole ID only that session counts, as in filterSessions
  const uuid = folded.match(UUID)?.[0];
  if (uuid) {
    return rows.flatMap((row) => {
      const found = row.sessions.filter(({ sessionId }) => sessionId.toLowerCase() === uuid);
      return found.length > 0 ? [withFirst(row, found)] : [];
    });
  }
  return rows.flatMap((row) => {
    const own = fold([row.title, row.project ?? '', row.summary].join('\n'));
    const inSession = (word: string, { sessionId, title }: RowSession) => sessionId.toLowerCase().startsWith(word) || fold(title).includes(word);
    if (!words.every((word) => own.includes(word) || row.sessions.some((session) => inSession(word, session)))) return [];
    const found = row.sessions.filter((session) => words.some((word) => !own.includes(word) && inSession(word, session)));
    return [withFirst(row, found)];
  });
}

/** The project a session belongs to */
export function projectOfSession(projects: ProjectEntry[], sessionId: string): string | null {
  return projects.find(({ sessions }) => sessions.some((session) => session.sessionId === sessionId))?.project ?? null;
}
