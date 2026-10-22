import { describe, expect, it } from 'vitest';
import { attachmentNote, movedSessionMessage, transferNotes, type GitState } from './transfer';

const from = { target: 'local', cwd: '/Users/me/repo' };
const to = { target: 'amedeo', cwd: '' };
const state = (overrides: Partial<GitState> = {}): GitState => ({
  branch: 'main',
  head: '0123456789abcdef0123456789abcdef01234567',
  changes: 0,
  unpushed: 0,
  ...overrides,
});

describe('transferNotes', () => {
  it('says both sides match when the code is the same and clean', () => {
    const notes = transferNotes('0451bf91-59ee', from, to, { source: state(), destination: state(), bytes: 10 });

    expect(notes).toEqual([
      { text: 'Moved session 0451bf91 from local:/Users/me/repo to amedeo (default directory).', level: 'info' },
      { text: 'Both sides are at main@0123456 with no uncommitted changes.', level: 'info' },
    ]);
  });

  it('warns about changes that were not moved and a different commit', () => {
    const notes = transferNotes('s', from, to, {
      source: state({ changes: 2, unpushed: 1 }),
      destination: state({ branch: 'main', head: 'fedcba9876543210', changes: 1 }),
      bytes: 10,
    });

    expect(notes.slice(1)).toEqual([
      { text: '2 uncommitted change(s) on local were not moved. Commit and push them there, then pull here.', level: 'error' },
      { text: '1 commit(s) on local are not pushed yet.', level: 'error' },
      { text: 'The code differs: local is at main@0123456, amedeo is at main@fedcba9.', level: 'error' },
      { text: '1 uncommitted change(s) already exist on amedeo.', level: 'error' },
    ]);
  });

  it('warns when the same commit is checked out on a different branch', () => {
    const notes = transferNotes('s', from, to, { source: state(), destination: state({ branch: 'other' }), bytes: 1 });

    expect(notes.slice(1)).toEqual([{ text: 'The code differs: local is at main@0123456, amedeo is at other@0123456.', level: 'error' }]);
  });

  it('does not count a branch without an upstream as unpushed', () => {
    const notes = transferNotes('s', from, to, { source: state({ unpushed: null }), destination: state(), bytes: 1 });

    expect(notes.map((n) => n.level)).toEqual(['info', 'info']);
  });

  it('warns when only the source is a git repository', () => {
    const notes = transferNotes('s', from, to, { source: state(), destination: null, bytes: 1 });

    expect(notes[1]).toEqual({ text: 'The directory on amedeo is not a git repository. The code there may differ from local.', level: 'error' });
  });

  it('says nothing about git when the source is not a repository', () => {
    const notes = transferNotes('s', from, to, { source: null, destination: state(), bytes: 1 });

    expect(notes).toHaveLength(1);
  });
});

describe('movedSessionMessage', () => {
  it('names the old and new locations', () => {
    expect(movedSessionMessage(from, { target: 'amedeo', cwd: '~/workspace/repo' })).toContain(
      'moved from local:/Users/me/repo to amedeo:~/workspace/repo.',
    );
  });
});

describe('attachmentNote', () => {
  const drafts = ['look at [@/tmp/beckwell/attachments/1.png] please'];

  it('warns when local attachments are carried to a remote target', () => {
    expect(attachmentNote(drafts, from, to, 'local')?.level).toBe('error');
  });

  it('says nothing when the destination can read the files or there are none', () => {
    expect(attachmentNote(drafts, from, { target: 'local', cwd: '/x' }, 'local')).toBeNull();
    expect(attachmentNote(drafts, { target: 'amedeo', cwd: '' }, { target: 'york', cwd: '' }, 'local')).toBeNull();
    expect(attachmentNote(['plain text'], from, to, 'local')).toBeNull();
  });
});
