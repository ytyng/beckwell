import { describe, expect, it } from 'vitest';
import { filterSessions } from './session-filter';
import type { SessionSummary } from '$ai-chat/types.ts';

const SESSIONS: SessionSummary[] = [
  { id: 'dead1234-0000-4000-8000-000000000001', title: 'Fix the Login form', updatedAt: 300 },
  { id: '0a1b2c3d-1111-4111-8111-000000000002', title: 'タブの復元を追加する', updatedAt: 200 },
  { id: 'ffee0011-2222-4222-8222-000000000003', title: '', updatedAt: null },
  { id: '0a1b9999-3333-4333-8333-000000000004', title: 'Remove dead code in the login flow', updatedAt: 100 },
];

const ids = (query: string) => filterSessions(SESSIONS, query).map((match) => match.session.id.slice(0, 8));

describe('filterSessions', () => {
  it('returns every session in the original order when the query is blank', () => {
    // Arrange / Act
    const matches = filterSessions(SESSIONS, '  \t ');

    // Assert
    expect(matches.map((match) => match.session)).toEqual(SESSIONS);
    expect(matches.every((match) => !match.byId)).toBe(true);
  });

  it('matches a word anywhere in the title, ignoring case', () => {
    // Arrange / Act / Assert
    expect(ids('LOGIN')).toEqual(['dead1234', '0a1b9999']);
  });

  it('requires every whitespace-separated word, in any order', () => {
    // Arrange / Act / Assert
    expect(ids('login  remove')).toEqual(['0a1b9999']);
    expect(ids('login nothing')).toEqual([]);
  });

  it('matches Japanese titles and treats full-width and half-width characters alike', () => {
    // Arrange / Act / Assert
    expect(ids('復元')).toEqual(['0a1b2c3d']);
    expect(ids('ｆｉｘ　ＦＯＲＭ')).toEqual(['dead1234']);
    expect(ids('ﾀﾌﾞ')).toEqual(['0a1b2c3d']);
  });

  it('matches the beginning of the session ID and marks the match as found by ID', () => {
    // Arrange / Act
    const matches = filterSessions(SESSIONS, '0A1B');

    // Assert
    expect(matches.map((match) => match.session.id.slice(0, 8))).toEqual(['0a1b2c3d', '0a1b9999']);
    expect(matches.every((match) => match.byId)).toBe(true);
  });

  it('does not match the middle of a session ID, so that hex-looking words only search titles', () => {
    // Arrange / Act
    const matches = filterSessions(SESSIONS, 'dead');

    // Assert: the first is the start of an ID, the fourth is a title. "1234" or "0000" in the middle of an ID is not picked up
    expect(matches.map((match) => [match.session.id.slice(0, 8), match.byId])).toEqual([
      ['dead1234', true],
      ['0a1b9999', false],
    ]);
    expect(ids('1234')).toEqual([]);
    expect(ids('0000')).toEqual([]);
  });

  it('combines a title word with an ID prefix', () => {
    // Arrange / Act
    const matches = filterSessions(SESSIONS, 'login 0a1b');

    // Assert
    expect(matches.map((match) => [match.session.id.slice(0, 8), match.byId])).toEqual([['0a1b9999', true]]);
  });

  it('finds an untitled session by its ID', () => {
    // Arrange / Act / Assert
    expect(ids('ffee0011-2222')).toEqual(['ffee0011']);
  });

  it('selects exactly the session of a complete UUID, whatever surrounds it', () => {
    // Arrange
    const uuid = '0a1b2c3d-1111-4111-8111-000000000002';

    // Act / Assert
    expect(ids(uuid)).toEqual(['0a1b2c3d']);
    expect(ids(uuid.toUpperCase())).toEqual(['0a1b2c3d']);
    expect(ids(`claude --resume ${uuid}`)).toEqual(['0a1b2c3d']);
    expect(ids(`~/.claude/projects/-Users-me-work/${uuid}.jsonl`)).toEqual(['0a1b2c3d']);
    expect(filterSessions(SESSIONS, `"${uuid}"`)[0].byId).toBe(true);
  });

  it('returns nothing for a complete UUID that is not in the list', () => {
    // Arrange / Act / Assert
    expect(ids('0a1b2c3d-1111-4111-8111-00000000000f')).toEqual([]);
  });

  it('matches IDs that are not UUIDs by prefix', () => {
    // Arrange
    const sessions: SessionSummary[] = [{ id: 'Thread-ABC', title: 'x', updatedAt: null }];

    // Act / Assert
    expect(filterSessions(sessions, 'thread-a')).toHaveLength(1);
    expect(filterSessions(sessions, 'abc')).toHaveLength(0);
  });

  it('also matches the tab name and summary saved for a session', () => {
    // Arrange
    const saved = new Map([['ffee0011-2222-4222-8222-000000000003', { title: 'ケーブル購入報告', summary: 'Amazon で USB ケーブルを買った', updatedAt: 1 }]]);

    // Act / Assert
    expect(filterSessions(SESSIONS, 'ケーブル', saved).map((m) => m.session.id.slice(0, 8))).toEqual(['ffee0011']);
    expect(filterSessions(SESSIONS, 'usb 報告', saved).map((m) => m.session.id.slice(0, 8))).toEqual(['ffee0011']);
    expect(filterSessions(SESSIONS, 'ケーブル').map((m) => m.session.id)).toEqual([]);
  });

  it('does not match a word made of the end of the title and the start of the summary', () => {
    // Arrange
    const saved = new Map([['dead1234-0000-4000-8000-000000000001', { title: 'abc', summary: 'def', updatedAt: 1 }]]);

    // Act / Assert
    expect(filterSessions(SESSIONS, 'cd', saved)).toEqual([]);
  });
});
