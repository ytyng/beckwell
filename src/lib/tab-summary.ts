// タブ名と要約の自動生成 (config.yaml の tabSummary。CYBERNEURA-DEV-1198)。
//
// 中身の変わったタブの最近の文字を Rust (tab_summary.rs) に渡し、LLM に名前と要約を作らせる。
// 名前はタブバーに、要約はホバーの説明かタブバーの下の欄に出す (tabSummary.display)。
// cyberneura/astragal の tab-summary.ts (CYBERNEURA-DEV-1197) と同じ方針で、いつ送るかだけをここで決める。
//
// - 送るのは、中身が変わってから IDLE_MS 動きが無いタブだけ。出力やストリーミングの最中に送っても
//   すぐ古くなる上に、CLI の起動が積み上がる
// - 同じタブは intervalSeconds に 1 回まで。前回と同じ文字なら送らない
// - 生成は同時に 1 つだけ (CLI の provider は 1 回で数秒〜数十秒かかる)
// - 待ち行列に入った後に中身が変わったら、列から外して待ち直す
// - 名前の幅と他のタブとの重複は Rust 側で揃える (他のタブの今の名前を一緒に渡す)
//
// ページ (+page.svelte) は Tauri に依存していて vitest で mount できないので、Tauri にも DOM にも
// 依存しない形にして、invoke とタイマーを差し替えてテストする (tab-summary.test.ts)。

import type { Item } from '$ai-chat/types.ts';

export type TabSummaryDisplay = 'tooltip' | 'bar';
export type TabSummaryConfig = { enabled: boolean; display: TabSummaryDisplay; intervalSeconds: number };
export type TabSummary = { title: string; summary: string };

// 中身が変わってから送るまでの待ち時間
export const IDLE_MS = 5_000;
// ターミナルタブで送る行数 (通常バッファの末尾から)。チャットタブはこの程度の文字数に揃える
export const CONTENT_LINES = 120;
export const CHAT_CONTENT_CHARS = 8_000;

export type SummarizerOptions = {
  intervalMs: number;
  idleMs?: number;
  // Rust の tab_summary_generate
  generate: (content: string, otherTitles: string[]) => Promise<TabSummary>;
  // 生成した名前と要約 (失敗した時は error に理由) を反映する。key は中身を取った時点の track の key
  apply: (id: number, result: { title?: string; summary: string; error?: boolean; key?: string | null }) => void;
  // 今タブに出ている名前
  title: (id: number) => string;
  now?: () => number;
  setTimer?: (callback: () => void, ms: number) => unknown;
  clearTimer?: (timer: unknown) => void;
  onError?: (error: unknown) => void;
};

type Tracked = {
  text: () => string;
  // 送ってよい状態か (チャットタブは応答の途中は送らない。応答が終わると touch される)
  quiet: () => boolean;
  // 中身が何の要約か (チャットタブのセッション ID)。生成を待つ間に別のセッションへ替わることがあるので、中身と同時に取る
  key: () => string | null;
  dirty: boolean;
  // 前回送った時刻 (ms)。0 は未送信
  lastRun: number;
  // 前回送ったもの (key と中身)
  lastContent: string;
  timer: unknown;
};

export class TabSummarizer {
  private readonly tabs = new Map<number, Tracked>();
  private readonly queue: number[] = [];
  private running = false;
  private disposed = false;
  private readonly idleMs: number;
  private readonly now: () => number;
  private readonly setTimer: (callback: () => void, ms: number) => unknown;
  private readonly clearTimer: (timer: unknown) => void;

  constructor(private readonly options: SummarizerOptions) {
    this.idleMs = options.idleMs ?? IDLE_MS;
    this.now = options.now ?? Date.now;
    this.setTimer = options.setTimer ?? ((callback, ms) => setTimeout(callback, ms));
    this.clearTimer = options.clearTimer ?? ((timer) => clearTimeout(timer as ReturnType<typeof setTimeout>));
  }

  // タブを追跡し始める。text はその時点の最近の中身を返す。quiet が false の間は送らない
  track(id: number, text: () => string, quiet: () => boolean = () => true, key: () => string | null = () => null) {
    if (this.disposed || this.tabs.has(id)) return;
    this.tabs.set(id, { text, quiet, key, dirty: false, lastRun: 0, lastContent: '', timer: undefined });
  }

  untrack(id: number) {
    const tab = this.tabs.get(id);
    if (!tab) return;
    this.clearTimer(tab.timer);
    this.tabs.delete(id);
    this.dropFromQueue(id);
  }

  // タブの中身が変わった時に呼ぶ (ターミナルの出力、チャットの項目の追加や応答の終わり)
  touch(id: number) {
    const tab = this.tabs.get(id);
    if (!tab) return;
    tab.dirty = true;
    this.dropFromQueue(id);
    this.schedule(id, tab, this.idleMs);
  }

  dispose() {
    this.disposed = true;
    for (const id of [...this.tabs.keys()]) this.untrack(id);
  }

  private dropFromQueue(id: number) {
    const index = this.queue.indexOf(id);
    if (index !== -1) this.queue.splice(index, 1);
  }

  private schedule(id: number, tab: Tracked, delay: number) {
    this.clearTimer(tab.timer);
    tab.timer = this.setTimer(() => this.onIdle(id, tab), delay);
  }

  private onIdle(id: number, tab: Tracked) {
    if (this.tabs.get(id) !== tab || !tab.dirty) return;
    // 応答の途中 (ストリーミングで項目の数が変わらないまま 5 秒たった時) は送らない。dirty のまま残し、
    // 応答の終わりの touch で待ち直す
    if (!tab.quiet()) return;
    const wait = tab.lastRun + this.options.intervalMs - this.now();
    if (tab.lastRun !== 0 && wait > 0) {
      // 間隔が空くまで待つ。その間の変化は dirty のまま残り、待った後にまとめて送る
      this.schedule(id, tab, wait);
      return;
    }
    if (!this.queue.includes(id)) this.queue.push(id);
    void this.drain();
  }

  private async drain() {
    if (this.running) return;
    this.running = true;
    try {
      for (let id = this.queue.shift(); id !== undefined; id = this.queue.shift()) {
        const tab = this.tabs.get(id);
        if (tab) await this.run(id, tab);
      }
    } finally {
      this.running = false;
    }
  }

  private async run(id: number, tab: Tracked) {
    tab.dirty = false;
    const content = tab.text().trim();
    const key = tab.key();
    // 同じ文字でも別のセッションなら送る (そのセッションの要約として覚えるため)
    const sent = `${key ?? ''}\n${content}`;
    if (!content || sent === tab.lastContent) return;
    tab.lastRun = this.now();
    tab.lastContent = sent;
    const otherTitles = [...this.tabs.keys()].filter((other) => other !== id).map((other) => this.options.title(other));
    try {
      const result = await this.options.generate(content, otherTitles);
      // 待っている間にタブが閉じられていたら捨てる
      if (this.tabs.get(id) !== tab) return;
      this.options.apply(id, { title: result.title, summary: result.summary, key });
    } catch (error) {
      if (this.tabs.get(id) !== tab) return;
      // 同じ中身でも次の変化の後に送り直す (ログインし直した・設定を直した後に、失敗の表示が残り続けないように)
      tab.lastContent = '';
      // 名前は変えずに、失敗した理由を要約の場所に出す (CLI が無い・未ログインに気付けるように)
      this.options.onError?.(error);
      this.options.apply(id, { summary: `Could not summarize this tab: ${String(error)}`, error: true });
    }
  }
}

// チャットタブの会話を、要約に渡す文字にする。新しい側の CHAT_CONTENT_CHARS 文字を残す。
// 思考と注記は入れない (思考は長いだけで、注記はアプリの表示)
export function chatSummaryText(items: readonly Item[]): string {
  const lines: string[] = [];
  for (const item of items) {
    if (item.kind === 'user') lines.push(`User: ${item.text}`);
    else if (item.kind === 'text') lines.push(`Assistant: ${item.text}`);
    else if (item.kind === 'tool_use') lines.push(`Tool ${item.name}${item.isError ? ' (failed)' : ''}`);
  }
  const text = lines.join('\n').trim();
  return text.length > CHAT_CONTENT_CHARS ? text.slice(text.length - CHAT_CONTENT_CHARS) : text;
}
