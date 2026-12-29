import { describe, expect, it } from 'vitest';
import { diffLines, diffRuns, editDiff, type DiffLine } from './edit-diff';

const marks = { add: '+', remove: '-', same: ' ', gap: '@', note: '\\' };
const show = (lines: DiffLine[]) => lines.map((line) => marks[line.kind] + line.text);

describe('diffLines', () => {
  it('keeps the lines in common and puts removed lines before added ones', () => {
    expect(show(diffLines('a\nconst limit = 100;\nz', 'a\nconst limit = 500;\nconst page = 1;\nz'))).toEqual([
      ' a', '-const limit = 100;', '+const limit = 500;', '+const page = 1;', ' z',
    ]);
    expect(show(diffLines('a\nb\nc\nd', 'a\nc\nx\nd'))).toEqual([' a', '-b', ' c', '+x', ' d']);
  });

  it('shows an insertion, a deletion and a change of only the line break', () => {
    expect(show(diffLines('', 'a\nb'))).toEqual(['+a', '+b']);
    expect(show(diffLines('a', ''))).toEqual(['-a']);
    expect(show(diffLines('a', 'a\n'))).toEqual([' a', '+']);
    expect(show(diffLines('a\r\nb', 'a\nb'))).toEqual(['-a\r', '+a', ' b']);
  });

  it('counts repeated lines once each', () => {
    expect(show(diffLines('x\nx', 'x\nx\nx'))).toEqual([' x', ' x', '+x']);
  });

  it('does not compare very large pieces', () => {
    const lines = (name: string) => Array.from({ length: 1500 }, (_, i) => (i === 700 ? 'common' : `${name}${i}`)).join('\n');
    const result = diffLines(lines('a'), lines('b'));
    expect(result).toHaveLength(3000);
    expect(result.slice(0, 1500).every((line) => line.kind === 'remove')).toBe(true);
    expect(result.slice(1500).every((line) => line.kind === 'add')).toBe(true);
  });
});

describe('editDiff of Claude', () => {
  it('reads Edit', () => {
    const [file, ...rest] = editDiff('Edit', { file_path: '/a.ts', old_string: 'a\nb', new_string: 'a\nc\nd', replace_all: false })!;
    expect(rest).toEqual([]);
    expect(file).toMatchObject({ path: '/a.ts', notes: [], added: 2, removed: 1 });
    expect(show(file.lines)).toEqual([' a', '-b', '+c', '+d']);
  });

  it('tells replace_all and the fields it does not know', () => {
    const [file] = editDiff('Edit', { file_path: '/a', old_string: 'a', new_string: 'b', replace_all: true, mode: 'force' })!;
    expect(file.notes).toEqual(['every occurrence', 'also: mode (see the JSON)']);
  });

  it('reads several edits of one file', () => {
    const [file] = editDiff('MultiEdit', { file_path: '/a', edits: [{ old_string: 'a', new_string: 'b' }, { old_string: 'c', new_string: '', replace_all: true }] })!;
    expect(show(file.lines)).toEqual(['@', '-a', '+b', '@every occurrence', '-c']);
    expect(file).toMatchObject({ added: 1, removed: 2 });
  });

  it('reads Write as a whole file', () => {
    const [file] = editDiff('Write', { file_path: '/a', content: 'x\n\ny\n' })!;
    expect(show(file.lines)).toEqual(['+x', '+', '+y']);
    expect(file).toMatchObject({ notes: ['whole file'], added: 3, removed: 0 });
    expect(show(editDiff('Write', { file_path: '/a', content: 'x' })![0].lines)).toEqual(['+x', '\\No newline at end of file']);
    expect(editDiff('Write', { file_path: '/a', content: '' })![0].lines).toEqual([]);
  });

  it('names a file_path inside one of several edits', () => {
    const [file] = editDiff('MultiEdit', { file_path: '/a', edits: [{ file_path: '/b', old_string: 'a', new_string: 'b' }] })!;
    expect(file.notes).toEqual(['also: file_path (see the JSON)']);
  });

  it('reads an edit with a very large number of lines', () => {
    const [file] = editDiff('Edit', { file_path: '/a', old_string: 'x\n'.repeat(300_000), new_string: '' })!;
    expect(file.removed).toBe(300_001);
  });

  it('leaves every other shape to the JSON', () => {
    expect(editDiff('Bash', { command: 'ls' })).toBeNull();
    expect(editDiff('mcp__files__Edit', { file_path: '/a', old_string: 'a', new_string: 'b' })).toBeNull();
    expect(editDiff('Edit', {})).toBeNull();
    expect(editDiff('Edit', { file_path: '/a', old_string: 'a' })).toBeNull();
    expect(editDiff('Edit', { file_path: '/a', old_string: 'a', new_string: 'b', replace_all: 'yes' })).toBeNull();
    expect(editDiff('Edit', { file_path: '/a', edits: [] })).toBeNull();
    expect(editDiff('Edit', { file_path: '/a', edits: [{ old_string: 'a', new_string: 'b' }], old_string: 'c', new_string: 'd' })).toBeNull();
    expect(editDiff('Write', { file_path: '/a', content: ['x'] })).toBeNull();
  });
});

describe('editDiff of Codex', () => {
  it('reads an addition, a deletion and an update', () => {
    const files = editDiff('Edit', {
      changes: [
        { path: 'new.txt', kind: { type: 'add' }, diff: 'one\ntwo\n' },
        { path: 'old.txt', kind: { type: 'delete' }, diff: 'gone\n' },
        { path: 'a.sql', kind: { type: 'update', move_path: 'b.sql' }, diff: '--- a.sql\n+++ b.sql\n@@ -1,3 +1,3 @@\n same\n--- comment\n+++ comment\n\\ No newline at end of file\n\nMoved to: b.sql' },
      ],
    })!;
    expect(files.map(({ path, notes, added, removed }) => ({ path, notes, added, removed }))).toEqual([
      { path: 'new.txt', notes: ['new file'], added: 2, removed: 0 },
      { path: 'old.txt', notes: ['deleted'], added: 0, removed: 1 },
      { path: 'a.sql', notes: ['moved to b.sql'], added: 1, removed: 1 },
    ]);
    expect(show(files[2].lines)).toEqual([
      '\\--- a.sql', '\\+++ b.sql', '@@@ -1,3 +1,3 @@', ' same', '--- comment', '+++ comment', '\\No newline at end of file', '\\', '\\Moved to: b.sql',
    ]);
  });

  it('leaves unknown changes to the JSON', () => {
    expect(editDiff('Edit', { changes: [] })).toBeNull();
    expect(editDiff('Edit', { changes: [{ path: 'a', kind: { type: 'chmod' }, diff: '' }] })).toBeNull();
    expect(editDiff('Edit', { changes: [{ path: 'a', kind: { type: 'add' } }] })).toBeNull();
    expect(editDiff('Edit', { changes: [{ path: 'a', kind: { type: 'update', move_path: ['b'] }, diff: '' }] })).toBeNull();
  });
});

describe('diffRuns', () => {
  it('joins consecutive lines of the same kind and keeps every line in the text', () => {
    const runs = diffRuns([{ kind: 'gap', text: '' }, { kind: 'remove', text: 'a' }, { kind: 'remove', text: 'b' }, { kind: 'add', text: '' }, { kind: 'same', text: 'c' }]);
    expect(runs).toEqual([
      { kind: 'gap', text: '···\n' },
      { kind: 'remove', text: '- a\n- b\n' },
      { kind: 'add', text: '+ \n' },
      { kind: 'same', text: '  c\n' },
    ]);
  });
});
