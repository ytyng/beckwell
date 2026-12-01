// 続きから始めるセッションの一覧の絞り込み
import type { SessionSummary } from '$ai-chat/types.ts';

// byId は、題ではなくセッション ID で一致したもの (一覧で ID を目立たせ、題と関係なく残った理由を見せる)
export type SessionMatch = { session: SessionSummary; byId: boolean };

const UUID = /[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}/;

// 全角と半角、大文字と小文字を区別しない
function fold(text: string): string {
  return text.normalize('NFKC').toLowerCase();
}

// 空白で区切った語を全て満たすセッションを、元の順のまま返す。語は題のどこかに含まれるか、ID の先頭と一致すればよい。
// ID を部分一致にしないのは、16 進の文字だけでできた語 (add、bad、dead など) で題を探した時に、
// 関係ないセッションが ID の途中で一致するため
export function filterSessions(sessions: SessionSummary[], query: string): SessionMatch[] {
  const folded = fold(query);
  // 完全な ID が含まれていれば、ほかの文字は見ない (`claude --resume <ID>` や記録のファイルのパスを貼っても選べるように)
  const uuid = folded.match(UUID)?.[0];
  if (uuid) {
    return sessions.filter((session) => session.id.toLowerCase() === uuid).map((session) => ({ session, byId: true }));
  }
  const terms = folded.split(/\s+/).filter(Boolean);
  const matches: SessionMatch[] = [];
  for (const session of sessions) {
    const title = fold(session.title);
    const id = session.id.toLowerCase();
    let byId = false;
    const matched = terms.every((term) => {
      if (title.includes(term)) return true;
      if (!id.startsWith(term)) return false;
      byId = true;
      return true;
    });
    if (matched) matches.push({ session, byId });
  }
  return matches;
}
