import type { Item } from '$ai-chat/types.ts';

// 利用者の番かどうか (CYBERNEURA-DEV-1105)。
//
// 権限確認 (permission) か質問 (question) の項目が返事を待っている間は、エージェントではなく利用者が
// 止めている。ChatTab はこれで「working…」の表示を消し、ページはタブに印を付けて色を変える
// (裏のタブで Allow / Deny を待たれていることに気づけるように)。
export function isWaitingForInput(items: readonly Item[]): boolean {
  return items.some((item) => (item.kind === 'permission' || item.kind === 'question') && !item.decision);
}

/**
 * タブバーのインジケーターに出す、エージェントの状態。
 * needs-answer は権限確認・質問の返事待ち、needs-prompt は次の指示待ち (どちらも利用者の番)
 */
export type AgentState = 'stopped' | 'needs-answer' | 'working' | 'needs-prompt';

export type AgentSituation = {
  /** プロセスを起動しているか、動いている */
  alive: boolean;
  /** 手元の中継は切れたが、エージェントは接続先で動いていて繋ぎ直せる (永続セッション) */
  canReconnect: boolean;
  ready: boolean;
  /** 今のプロセスから出力が届いた。Claude は最初の要求を書けただけで ready になり、繋がらない接続先でも ready が立つ */
  responded: boolean;
  busy: boolean;
  waitingForInput: boolean;
};

export function agentState(now: AgentSituation): AgentState {
  // 返事待ちの項目は、プロセスが終わっても返事の無いまま残る。届ける先が無くなったら促さない
  if (now.waitingForInput && (now.alive || now.canReconnect)) return 'needs-answer';
  if (!now.alive) return 'stopped';
  return now.busy || !now.ready || !now.responded ? 'working' : 'needs-prompt';
}
