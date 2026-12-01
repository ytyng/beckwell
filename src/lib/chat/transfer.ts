// セッションを別の接続先へ移した後に出す注記と、移した先の入力欄に入れておく文。
// 移すのは会話の記録だけなので、ソースコードの状態が両側で違うかを git の状態から知らせる
import type { NoteLevel } from '$ai-chat/types.ts';

// Rust の claude_transfer::GitState
export type GitState = { branch: string; head: string; changes: number; unpushed: number | null };
// Rust の claude_transfer::TransferResult。git の管理下に無い側は null
export type TransferResult = { source: GitState | null; destination: GitState | null; bytes: number };

// 移す元 / 移す先。cwd が空なら接続先の既定のディレクトリ
export type Place = { target: string; cwd: string };

export type TransferNote = { text: string; level: NoteLevel };

export function describePlace(place: Place): string {
  return place.cwd ? `${place.target}:${place.cwd}` : `${place.target} (default directory)`;
}

function describeCommit(state: GitState): string {
  return `${state.branch}@${state.head.slice(0, 7)}`;
}

export function transferNotes(sessionId: string, from: Place, to: Place, result: TransferResult): TransferNote[] {
  const notes: TransferNote[] = [
    { text: `Moved session ${sessionId.slice(0, 8)} from ${describePlace(from)} to ${describePlace(to)}.`, level: 'info' },
  ];
  const { source, destination } = result;
  if (!source) return notes;
  if (!destination) {
    notes.push({ text: `The directory on ${to.target} is not a git repository. The code there may differ from ${from.target}.`, level: 'error' });
    return notes;
  }

  const warnings: string[] = [];
  if (source.changes > 0) {
    warnings.push(`${source.changes} uncommitted change(s) on ${from.target} were not moved. Commit and push them there, then pull here.`);
  }
  if (source.unpushed !== null && source.unpushed > 0) {
    warnings.push(`${source.unpushed} commit(s) on ${from.target} are not pushed yet.`);
  }
  if (source.head !== destination.head || source.branch !== destination.branch) {
    warnings.push(`The code differs: ${from.target} is at ${describeCommit(source)}, ${to.target} is at ${describeCommit(destination)}.`);
  }
  if (destination.changes > 0) {
    warnings.push(`${destination.changes} uncommitted change(s) already exist on ${to.target}.`);
  }
  if (warnings.length === 0) {
    notes.push({ text: `Both sides are at ${describeCommit(source)} with no uncommitted changes.`, level: 'info' });
  }
  return notes.concat(warnings.map((text) => ({ text, level: 'error' })));
}

// 移した先で最初に送る文の下書き。それまでの会話に出てくるパスは移す前の場所のものなので、エージェントに知らせる
export function movedSessionMessage(from: Place, to: Place): string {
  return [
    `This session was moved from ${describePlace(from)} to ${describePlace(to)}.`,
    'File paths in the earlier messages refer to the old location. Use the current working directory from now on, and check `git status` before editing.',
  ].join('\n');
}

// 手元で添付した画像の印 ([@/tmp/...]。attachments.ts の attachmentMarker)。
// 移す先へ持っていく下書きにあっても、手元以外の接続先からはそのファイルを読めない
const LOCAL_ATTACHMENT = /\[@\//;

export function attachmentNote(drafts: string[], from: Place, to: Place, local: string): TransferNote | null {
  if (from.target !== local || to.target === local) return null;
  if (!drafts.some((text) => LOCAL_ATTACHMENT.test(text))) return null;
  return {
    text: `The draft contains images attached on this computer ([@/...]). ${to.target} cannot read them; attach them again or remove the markers before sending.`,
    level: 'error',
  };
}
