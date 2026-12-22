// The note shown after moving a session to another connection target, and the text put in the input field at the destination.
// Only the conversation record is moved, so use the git state to tell whether the source code differs between the two sides
import type { NoteLevel } from '$ai-chat/types.ts';

// Rust's claude_transfer::GitState
export type GitState = { branch: string; head: string; changes: number; unpushed: number | null };
// Rust's claude_transfer::TransferResult. null for a side that is not under git
export type TransferResult = { source: GitState | null; destination: GitState | null; bytes: number };

// Source / destination. An empty cwd means the connection target's default directory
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

// Draft of the first message to send at the destination. Paths mentioned in the conversation so far are from the old location, so tell the agent
export function movedSessionMessage(from: Place, to: Place): string {
  return [
    `This session was moved from ${describePlace(from)} to ${describePlace(to)}.`,
    'File paths in the earlier messages refer to the old location. Use the current working directory from now on, and check `git status` before editing.',
  ].join('\n');
}

// Markers of images attached locally ([@/tmp/...]; attachmentMarker in attachments.ts).
// Even if they are in the draft carried over to the destination, connection targets other than the local machine cannot read those files
const LOCAL_ATTACHMENT = /\[@\//;

export function attachmentNote(drafts: string[], from: Place, to: Place, local: string): TransferNote | null {
  if (from.target !== local || to.target === local) return null;
  if (!drafts.some((text) => LOCAL_ATTACHMENT.test(text))) return null;
  return {
    text: `The draft contains images attached on this computer ([@/...]). ${to.target} cannot read them; attach them again or remove the markers before sending.`,
    level: 'error',
  };
}
