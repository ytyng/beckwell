// 応答待ちの間に送られた指示を溜めておく列。エージェントが受け付けられる状態になるたびに、古いものから 1 つずつ送る。
// 送られるまでは画面の textarea で書き換えられる

export type QueuedMessage = { id: number; text: string };

let nextId = 0;

export function createQueued(text: string): QueuedMessage {
  return { id: ++nextId, text };
}

// 複数の指示を 1 つにまとめる時の区切り
export const MERGE_SEPARATOR = '\n\n';

// index 番目の指示を、1 つ上の指示の末尾に連結して取り除く (↑+ ボタン)。先頭は連結先が無いので何もしない
export function mergeUp(queue: QueuedMessage[], index: number): boolean {
  if (index <= 0 || index >= queue.length) return false;
  const above = queue[index - 1];
  const text = queue[index].text;
  above.text = above.text && text ? `${above.text}${MERGE_SEPARATOR}${text}` : above.text || text;
  queue.splice(index, 1);
  return true;
}

// 次に送る指示を列から取り出す。空にされた指示は送らずに捨てる。送るものが無ければ null
export function takeNext(queue: QueuedMessage[]): string | null {
  while (queue.length > 0) {
    const text = queue.shift()!.text.trim();
    if (text) return text;
  }
  return null;
}

// 列の先頭を送ってよい状態か。held は Stop / Restart の後に、利用者が Resume するまで送らない印。
// responded は今のプロセスから出力が 1 つでも届いたか。Claude は最初の要求を書けただけで ready になるので、
// これを見ないと、起動できない時 (claude が無い、ssh が繋がらない) に、届かない指示を列から取り出して失う
export type DispatchState = {
  queued: number;
  held: boolean;
  busy: boolean;
  ready: boolean;
  responded: boolean;
  running: boolean;
  starting: boolean;
};

export function canDispatch(state: DispatchState): boolean {
  return state.queued > 0 && !state.held && !state.busy && state.ready && state.responded && state.running && !state.starting;
}

// textarea の高さ (行数)。1 行の指示が多いので小さく始め、長いものは 6 行で止めてスクロールさせる
export function rowsFor(text: string): number {
  return Math.min(6, Math.max(1, text.split('\n').length));
}
