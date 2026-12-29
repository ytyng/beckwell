// Turns the input of a file editing tool into the lines of a diff (CYBERNEURA-DEV-1709).
// Only what is in the input is used: neither Git nor the files on the target are read, so it works the same on every target.
// The user decides Allow / Deny from this, so nothing in the input may be dropped silently: what has no place in the diff goes
// to `notes`, and an input of an unknown shape returns null (the caller shows the JSON).

/** gap: the boundary between places in the file. note: text that is not a line of the file */
export type DiffLineKind = 'add' | 'remove' | 'same' | 'gap' | 'note';
export type DiffLine = { kind: DiffLineKind; text: string };
export type FileDiff = { path: string; notes: string[]; lines: DiffLine[]; added: number; removed: number };

type Input = Record<string, unknown>;

// Comparing takes (old lines x new lines) steps. Beyond this the lines are not compared: all of the old, then all of the new
const MAX_COMPARED_CELLS = 1_000_000;

const NO_FINAL_NEWLINE = 'No newline at end of file';

export function editDiff(toolName: string, input: Input): FileDiff[] | null {
  switch (toolName) {
    case 'Edit':
    case 'MultiEdit':
      return Array.isArray(input.changes) ? codexChanges(input) : claudeEdit(input);
    case 'Write':
      return claudeWrite(input);
    default:
      return null;
  }
}

function fileDiff(path: string, notes: string[], lines: DiffLine[]): FileDiff {
  const count = (kind: DiffLineKind) => lines.filter((line) => line.kind === kind).length;
  return { path, notes, lines, added: count('add'), removed: count('remove') };
}

/** Fields the diff does not show, so that they are at least visible by name (their values are in the JSON) */
function otherFields(input: Input, known: string[]): string[] {
  const others = Object.keys(input).filter((key) => !known.includes(key));
  return others.length > 0 ? [`also: ${others.join(', ')} (see the JSON)`] : [];
}

const isObject = (value: unknown): value is Input => typeof value === 'object' && value !== null && !Array.isArray(value);

// Claude's Edit (old_string / new_string), and the form with several edits of one file (edits)
function claudeEdit(input: Input): FileDiff[] | null {
  if (typeof input.file_path !== 'string') return null;
  const several = input.edits !== undefined;
  const edits: unknown = several ? input.edits : [input];
  if (!Array.isArray(edits) || edits.length === 0) return null;
  // Both forms at once: which one is used is not known
  if (several && (input.old_string !== undefined || input.new_string !== undefined)) return null;
  // Not push(...lines): an edit can have more lines than a call can have arguments
  let lines: DiffLine[] = [];
  const notes = several ? otherFields(input, ['file_path', 'edits']) : [];
  for (const edit of edits) {
    if (!isObject(edit) || typeof edit.old_string !== 'string' || typeof edit.new_string !== 'string') return null;
    if (edit.replace_all !== undefined && typeof edit.replace_all !== 'boolean') return null;
    if (several) lines.push({ kind: 'gap', text: edit.replace_all ? 'every occurrence' : '' });
    else if (edit.replace_all) notes.push('every occurrence');
    notes.push(...otherFields(edit, [...(several ? [] : ['file_path']), 'old_string', 'new_string', 'replace_all']));
    lines = lines.concat(diffLines(edit.old_string, edit.new_string));
  }
  return [fileDiff(input.file_path, notes, lines)];
}

// Claude's Write replaces the whole file. What the file had before is not in the input
function claudeWrite(input: Input): FileDiff[] | null {
  if (typeof input.file_path !== 'string' || typeof input.content !== 'string') return null;
  return [fileDiff(input.file_path, ['whole file', ...otherFields(input, ['file_path', 'content'])], wholeFile('add', input.content))];
}

// Codex's fileChange. diff is a unified diff for an update, and the content of the file for an addition or a deletion
function codexChanges(input: Input): FileDiff[] | null {
  const files: FileDiff[] = [];
  const outer = otherFields(input, ['changes']);
  for (const change of input.changes as unknown[]) {
    if (!isObject(change) || typeof change.path !== 'string' || typeof change.diff !== 'string') return null;
    const kind = isObject(change.kind) ? change.kind : { type: change.kind };
    const notes = [...outer, ...otherFields(change, ['path', 'diff', 'kind']), ...otherFields(kind, ['type', 'move_path'])];
    if (typeof kind.move_path === 'string') notes.unshift(`moved to ${kind.move_path}`);
    else if (kind.move_path !== undefined && kind.move_path !== null) return null;
    if (kind.type === 'add') files.push(fileDiff(change.path, ['new file', ...notes], wholeFile('add', change.diff)));
    else if (kind.type === 'delete') files.push(fileDiff(change.path, ['deleted', ...notes], wholeFile('remove', change.diff)));
    else if (kind.type === 'update') files.push(fileDiff(change.path, notes, unifiedLines(change.diff)));
    else return null;
  }
  return files.length > 0 ? files : null;
}

function wholeFile(kind: 'add' | 'remove', content: string): DiffLine[] {
  if (content === '') return [];
  const lines: DiffLine[] = content.split('\n').map((text) => ({ kind, text }));
  if (content.endsWith('\n')) lines.pop();
  else lines.push({ kind: 'note', text: NO_FINAL_NEWLINE });
  return lines;
}

function unifiedLines(diff: string): DiffLine[] {
  const source = diff.split('\n');
  if (source.at(-1) === '') source.pop();
  // The headers of the file (---, +++) come only before the first hunk. After it, "--- x" is the removed line "-- x"
  let inHunk = false;
  return source.map((line): DiffLine => {
    if (line.startsWith('@@')) {
      inHunk = true;
      return { kind: 'gap', text: line };
    }
    const text = line.slice(1);
    if (inHunk && line.startsWith('+')) return { kind: 'add', text };
    if (inHunk && line.startsWith('-')) return { kind: 'remove', text };
    if (inHunk && line.startsWith(' ')) return { kind: 'same', text };
    if (inHunk && line.startsWith('\\')) return { kind: 'note', text: text.trim() };
    // Codex adds "Moved to: <path>" after the hunks
    return { kind: 'note', text: line };
  });
}

/** The lines that turn before into after. The pieces are parts of a file, so an empty last line is a line break that is added or removed */
export function diffLines(before: string, after: string): DiffLine[] {
  const a = before === '' ? [] : before.split('\n');
  const b = after === '' ? [] : after.split('\n');
  let start = 0;
  while (start < a.length && start < b.length && a[start] === b[start]) start++;
  let end = 0;
  while (end < a.length - start && end < b.length - start && a[a.length - 1 - end] === b[b.length - 1 - end]) end++;
  const same = (text: string): DiffLine => ({ kind: 'same', text });
  return [...a.slice(0, start).map(same), ...compare(a.slice(start, a.length - end), b.slice(start, b.length - end)), ...a.slice(a.length - end).map(same)];
}

// The longest common subsequence of lines. Within a changed place, the removed lines come before the added ones
function compare(a: string[], b: string[]): DiffLine[] {
  const remove = (text: string): DiffLine => ({ kind: 'remove', text });
  const add = (text: string): DiffLine => ({ kind: 'add', text });
  if (a.length * b.length > MAX_COMPARED_CELLS) return [...a.map(remove), ...b.map(add)];
  // common[i * width + j]: the number of common lines between a from i and b from j
  const width = b.length + 1;
  const common = new Uint32Array((a.length + 1) * width);
  for (let i = a.length - 1; i >= 0; i--) {
    for (let j = b.length - 1; j >= 0; j--) {
      common[i * width + j] = a[i] === b[j] ? common[(i + 1) * width + j + 1] + 1 : Math.max(common[(i + 1) * width + j], common[i * width + j + 1]);
    }
  }
  const lines: DiffLine[] = [];
  let i = 0;
  let j = 0;
  while (i < a.length || j < b.length) {
    if (i < a.length && j < b.length && a[i] === b[j]) {
      lines.push({ kind: 'same', text: a[i++] });
      j++;
    } else if (i < a.length && (j === b.length || common[(i + 1) * width + j] >= common[i * width + j + 1])) {
      lines.push(remove(a[i++]));
    } else {
      lines.push(add(b[j++]));
    }
  }
  return lines;
}

const PREFIX: Record<DiffLineKind, string> = { add: '+ ', remove: '- ', same: '  ', gap: '', note: '\\ ' };

/** Consecutive lines of the same kind joined into one text (one element per run, not per line: a written file can have thousands) */
export function diffRuns(lines: DiffLine[]): DiffLine[] {
  const runs: DiffLine[] = [];
  for (const { kind, text } of lines) {
    const line = `${kind === 'gap' && text === '' ? '···' : PREFIX[kind] + text}\n`;
    const last = runs.at(-1);
    if (last && last.kind === kind) last.text += line;
    else runs.push({ kind, text: line });
  }
  return runs;
}
