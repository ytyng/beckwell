import { describe, expect, it } from 'vitest';
import { parsePersistentSessions } from './persistent';

describe('parsePersistentSessions', () => {
  it('reads the id, time, directory and first message of each session', () => {
    // Arrange
    const output = [
      '@@persistent aaa 1700000000',
      '@@cwd /home/u/repo',
      '{"type":"user","message":{"role":"user","content":"fix the bug"},"session_id":"s"}',
      '@@persistent bbb ',
      '@@cwd /tmp',
      '',
    ].join('\n');

    // Act
    const sessions = parsePersistentSessions(output);

    // Assert
    expect(sessions).toEqual([
      { id: 'aaa', title: 'fix the bug', cwd: '/home/u/repo', updatedAt: 1700000000 },
      { id: 'bbb', title: '', cwd: '/tmp', updatedAt: null },
    ]);
  });
});
