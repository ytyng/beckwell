import type { Item } from '$ai-chat/types.ts';

// 利用者の番かどうか (CYBERNEURA-DEV-1105)。
//
// 権限確認 (permission) か質問 (question) の項目が返事を待っている間は、エージェントではなく利用者が
// 止めている。ChatTab はこれで「working…」の表示を消し、ページはタブに印を付けて色を変える
// (裏のタブで Allow / Deny を待たれていることに気づけるように)。
export function isWaitingForInput(items: readonly Item[]): boolean {
  return items.some((item) => (item.kind === 'permission' || item.kind === 'question') && !item.decision);
}
