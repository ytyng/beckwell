import { describe, expect, it } from 'vitest';
import type { SavedSessionSummaries } from '$lib/chat/session-summaries';
import { filterRows, projectOfSession, projectRows, type ProjectEntry } from './project-list';

const projects: ProjectEntry[] = [
  { project: 'p-old', title: 'Old', status: 'done', updatedAt: '2026-01-01T00:00:00Z', sessions: [{ agent: 'claude', sessionId: 'c1' }, { agent: 'codex', sessionId: 'x1' }, { agent: 'gone', sessionId: 'g1' }] },
  { project: 'p-new', title: '', status: 'active', updatedAt: '2026-03-01T00:00:00Z', sessions: [] },
];
const at = (iso: string) => Date.parse(iso) / 1000;
const sessions = [
  { id: 'c1', title: 'first words', updatedAt: at('2026-04-01T00:00:00Z') },
  { id: 'free', title: 'No project', updatedAt: at('2026-02-01T00:00:00Z') },
] as never[];
const saved = new Map([['x1', { title: 'Codex part', summary: 'What was done' }]]) as unknown as SavedSessionSummaries;
const rows = projectRows(projects, sessions, saved, 'claude');

describe('projectRows', () => {
  it('lists the projects with the sessions that belong to none, the last used first', () => {
    // A conversation went on in p-old after its record was written
    expect(rows.map(({ project, title }) => [project, title])).toEqual([['p-old', 'Old'], ['p-new', 'p-new'], [null, 'No project']]);
    expect(rows[0].done).toBe(true);
  });

  it('tells who worked on a project, the latest session first', () => {
    expect(rows[0].sessions).toEqual([{ agent: 'codex', sessionId: 'x1', title: 'Codex part' }, { agent: 'claude', sessionId: 'c1', title: 'first words' }]);
    expect(rows[0].summary).toBe('What was done');
    expect(rows[2].sessions).toEqual([{ agent: 'claude', sessionId: 'free', title: 'No project' }]);
  });
});

describe('filterRows', () => {
  it('looks for every word, in the titles, the folder, the summary or at the start of a session ID', () => {
    const found = (query: string) => filterRows(rows, query).map(({ title }) => title);
    expect(found('')).toHaveLength(3);
    expect(found('ＯＬＤ done')).toEqual(['Old']);
    expect(found('p-new')).toEqual(['p-new']);
    expect(found('fre')).toEqual(['No project']);
    expect(found('ree')).toEqual([]);
  });

  it('puts the session that was looked for first, so that it is the one opened', () => {
    const first = (query: string) => filterRows(rows, query).map(({ sessions }) => sessions[0]?.sessionId);
    expect(first('old')).toEqual(['x1']);
    expect(first('c1')).toEqual(['c1']);
    expect(first('old first')).toEqual(['c1']);
  });

  it('takes a whole session ID out of a pasted command', () => {
    const id = '0193a5b2-1111-4222-8333-444455556666';
    const entry: ProjectEntry = { project: 'p', title: 'P', status: 'active', updatedAt: '', sessions: [{ agent: 'claude', sessionId: id }, { agent: 'codex', sessionId: 'x2' }] };
    const mentions: ProjectEntry = { ...entry, project: 'q', title: `About ${id}`, sessions: [] };
    const found = filterRows([...projectRows([mentions, entry], [], new Map(), 'claude'), ...rows], `claude --resume ${id.toUpperCase()}`);
    expect(found.map(({ sessions }) => sessions[0].sessionId)).toEqual([id]);
  });
});

it('finds the project of a session', () => {
  expect([projectOfSession(projects, 'x1'), projectOfSession(projects, 'free')]).toEqual(['p-old', null]);
});
