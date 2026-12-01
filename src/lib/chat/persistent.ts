// 永続セッション (接続先で切り離して動かしている Claude) の一覧の解釈 (Rust の persistent_sessions が返す文字列を読む)
import { userText } from '$ai-chat/claude-sessions.ts';

// updatedAt は秒 (分からなければ null)。title は最初のメッセージ (まだ送っていなければ空)
export type PersistentSummary = { id: string; title: string; cwd: string; updatedAt: number | null };

// 「@@persistent <ID> <更新時刻>」「@@cwd <ディレクトリ>」の後に、最初の利用者のメッセージの行 (あれば) が続く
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
      // 解釈できない行は題にしない
    }
  }
  return sessions;
}
