// Parsing of the list of persistent sessions (Claude running detached on the connection target) (reads the string returned by Rust's persistent_sessions)
import { userText } from '$ai-chat/claude-sessions.ts';

// updatedAt is in seconds (null if unknown). title is the first message (empty if nothing has been sent yet)
export type PersistentSummary = { id: string; title: string; cwd: string; updatedAt: number | null };

// "@@persistent <ID> <update time>" and "@@cwd <directory>" are followed by the line of the user's first message (if any)
export function parsePersistentSessions(output: string): PersistentSummary[] {
  const sessions: PersistentSummary[] = [];
  for (const line of output.split('\n')) {
    if (line.startsWith('@@persistent ')) {
      const [, id, seconds] = line.split(' ');
      const updatedAt = Number(seconds);
      if (id) sessions.push({ id, title: '', cwd: '', updatedAt: seconds && Number.isFinite(updatedAt) ? updatedAt : null });
      continue;
    }
    const current = sessions[sessions.length - 1];
    if (!current) continue;
    if (line.startsWith('@@cwd ')) {
      current.cwd = line.slice('@@cwd '.length).trim();
      continue;
    }
    if (!line.startsWith('{') || current.title) continue;
    try {
      current.title = userText(JSON.parse(line).message?.content) ?? '';
    } catch {
      // Do not use unparsable lines as the title
    }
  }
  return sessions;
}
