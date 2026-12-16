// 終了した時のタブを次の起動で開き直すための、タブの状態の形と、その保存のタイミング。
//
// 状態は Rust (tab_state.rs) が設定ファイルと同じディレクトリの tabs.json に置く。終了の瞬間にはフロントは動けない
// (WebView が先に壊れる) ので、終了時ではなく、状態が変わるたびに書く (SaveScheduler で間引く)。
// 読む時は、壊れた値や設定から消えた接続先のタブを捨てて、開けるものだけにする (restorableTabs)。
//
// ページ (+page.svelte) は Tauri に依存していて vitest で mount できないので、ここは Tauri にも DOM にも依存させない

import { agentChoices, isAgent, isChatAgent, LOCAL_TARGET, type Agent, type ChatAgent, type TargetInfo } from './tab-spec';

export const TAB_STATE_VERSION = 1;

// 変わってから書くまでの待ち時間と、変わり続けている時でも書く間隔
export const SAVE_DELAY_MS = 1_000;
export const SAVE_MAX_WAIT_MS = 5_000;

// タブの右に開いていたサブターミナル (幅は開く時に計算し直す)
export type SavedSide = { cwd: string | null };

export type SavedLauncherTab = { kind: 'launcher' };
// cwd はローカルならシェルが今いるディレクトリ、リモートなら開いた時の指定。draft は入力エリアの下書き。
// autoTitle / summary は LLM が付けたタブ名と要約。userTitle は利用者が付けたタブ名 (CYBERNEURA-DEV-1512)、
// userSummary は利用者がコマンドラインの --summary で指定した要約
export type SavedTerminalTab = { kind: 'terminal'; target: string; agent: Agent; cwd?: string; draft?: string; autoTitle?: string; userTitle?: string; summary?: string; userSummary?: string; side?: SavedSide };
// resume は続きにするセッションの ID (記録がディスクにあると分かる時だけ)。persistent は永続セッションのタブで、
// attach は繋ぎ直す永続セッションの ID
export type SavedChatTab = {
  kind: 'chat';
  target: string;
  agent: ChatAgent;
  cwd?: string;
  resume?: string;
  persistent?: boolean;
  attach?: string;
  model?: string;
  draft?: string;
  // 下書きの記録 (chat/drafts.ts) の open と対にするための、タブごとの ID
  draftId?: string;
  autoTitle?: string;
  userTitle?: string;
  summary?: string;
  userSummary?: string;
  side?: SavedSide;
};
export type SavedTab = SavedLauncherTab | SavedTerminalTab | SavedChatTab;

// active は前面のタブの位置 (tabs の添字)。タブが無ければ null
export type SavedState = { version: typeof TAB_STATE_VERSION; active: number | null; tabs: SavedTab[] };

export function serializeState(state: SavedState): string {
  return JSON.stringify(state);
}

function optionalString(value: unknown): string | undefined {
  return typeof value === 'string' && value !== '' ? value : undefined;
}

function parseSide(value: unknown): SavedSide | undefined {
  if (!value || typeof value !== 'object') return undefined;
  const cwd = (value as { cwd?: unknown }).cwd;
  return { cwd: typeof cwd === 'string' ? cwd : null };
}

function parseTab(value: unknown): SavedTab | null {
  if (!value || typeof value !== 'object') return null;
  const tab = value as Record<string, unknown>;
  if (tab.kind === 'launcher') return { kind: 'launcher' };
  if (typeof tab.target !== 'string' || tab.target === '') return null;
  if (tab.kind === 'terminal') {
    // pi は 0.58.0 で外した (CYBERNEURA-DEV-1573)。そのターミナルタブは、入力エリアの下書きを失わないよう素のシェルで開き直す
    const agent = tab.agent === 'pi' ? 'shell' : tab.agent;
    if (!isAgent(agent)) return null;
    return {
      kind: 'terminal',
      target: tab.target,
      agent,
      cwd: optionalString(tab.cwd),
      draft: optionalString(tab.draft),
      autoTitle: optionalString(tab.autoTitle),
      userTitle: optionalString(tab.userTitle),
      summary: optionalString(tab.summary),
      userSummary: optionalString(tab.userSummary),
      side: parseSide(tab.side),
    };
  }
  if (tab.kind === 'chat') {
    if (!isChatAgent(tab.agent)) return null;
    return {
      kind: 'chat',
      target: tab.target,
      agent: tab.agent,
      cwd: optionalString(tab.cwd),
      resume: optionalString(tab.resume),
      persistent: tab.persistent === true ? true : undefined,
      attach: optionalString(tab.attach),
      model: optionalString(tab.model),
      draft: optionalString(tab.draft),
      draftId: optionalString(tab.draftId),
      autoTitle: optionalString(tab.autoTitle),
      userTitle: optionalString(tab.userTitle),
      summary: optionalString(tab.summary),
      userSummary: optionalString(tab.userSummary),
      side: parseSide(tab.side),
    };
  }
  return null;
}

// 保存した文字列を読む。無い・壊れている・知らない版なら null。読めないタブは飛ばす (その分だけ active の位置は前にずれる)
export function parseSavedState(text: string | null | undefined): SavedState | null {
  if (!text) return null;
  let parsed: unknown;
  try {
    parsed = JSON.parse(text);
  } catch {
    return null;
  }
  if (!parsed || typeof parsed !== 'object') return null;
  const state = parsed as Record<string, unknown>;
  if (state.version !== TAB_STATE_VERSION || !Array.isArray(state.tabs)) return null;
  const tabs: SavedTab[] = [];
  let active: number | null = null;
  state.tabs.forEach((value, index) => {
    const tab = parseTab(value);
    if (!tab) return;
    if (index === state.active) active = tabs.length;
    tabs.push(tab);
  });
  return { version: TAB_STATE_VERSION, active, tabs };
}

// 今の設定で開けるタブだけにする。設定から消えた接続先と、その接続先で使えなくなったエージェントのタブは落とす
// (ローカルに寄せると、別の接続先のセッションの続きをローカルで始めてしまう)。永続セッションは ssh の接続先でしか
// 動かないので、それ以外では普通のタブにする
export function restorableTabs(state: SavedState, targets: TargetInfo[]): { tabs: SavedTab[]; active: number | null; dropped: SavedTab[] } {
  const tabs: SavedTab[] = [];
  const dropped: SavedTab[] = [];
  let active: number | null = null;
  state.tabs.forEach((tab, index) => {
    const keep = openable(tab, targets);
    if (keep) {
      if (index === state.active) active = tabs.length;
      tabs.push(keep);
    } else {
      dropped.push(tab);
    }
  });
  return { tabs, active, dropped };
}

function openable(tab: SavedTab, targets: TargetInfo[]): SavedTab | null {
  if (tab.kind === 'launcher') return tab;
  const target = targets.find((t) => t.name === tab.target);
  if (!target) return null;
  const choices = agentChoices(tab.kind, target);
  if (!choices.some((c) => c.agent === tab.agent && !c.disabled)) return null;
  if (tab.kind === 'chat' && tab.persistent && !(tab.agent === 'claude' && target.kind === 'ssh')) {
    return { ...tab, persistent: undefined, attach: undefined };
  }
  return tab;
}

// 接続先の設定 (config.yaml の targets) が無いと開けないタブがあるか。設定を読めない起動では、これらは開けずに
// 消える (ターミナルタブは起動の失敗で取り除かれる) ので、ページはその間 tabs.json を書かない
export function needsTargetConfig(state: SavedState): boolean {
  return state.tabs.some((tab) => tab.kind !== 'launcher' && tab.target !== LOCAL_TARGET);
}

export type SchedulerOptions = {
  delayMs?: number;
  maxWaitMs?: number;
  now?: () => number;
  setTimer?: (callback: () => void, ms: number) => unknown;
  clearTimer?: (timer: unknown) => void;
};

// 保存を間引く。schedule のたびに delayMs 待ち直すが、最初の schedule から maxWaitMs たったら待たずに書く
// (ターミナルの出力が続いている間も、ときどきは書く)。save は前の save が終わってから呼ぶ
export class SaveScheduler {
  private timer: unknown = undefined;
  // 待ち始めた時刻。待っていない間は null
  private since: number | null = null;
  private chain: Promise<void> = Promise.resolve();
  private disposed = false;
  private readonly delayMs: number;
  private readonly maxWaitMs: number;
  private readonly now: () => number;
  private readonly setTimer: (callback: () => void, ms: number) => unknown;
  private readonly clearTimer: (timer: unknown) => void;

  constructor(
    private readonly save: () => Promise<void> | void,
    options: SchedulerOptions = {},
  ) {
    this.delayMs = options.delayMs ?? SAVE_DELAY_MS;
    this.maxWaitMs = options.maxWaitMs ?? SAVE_MAX_WAIT_MS;
    this.now = options.now ?? Date.now;
    this.setTimer = options.setTimer ?? ((callback, ms) => setTimeout(callback, ms));
    this.clearTimer = options.clearTimer ?? ((timer) => clearTimeout(timer as ReturnType<typeof setTimeout>));
  }

  schedule() {
    if (this.disposed) return;
    const now = this.now();
    if (this.since === null) this.since = now;
    if (this.timer !== undefined) this.clearTimer(this.timer);
    const wait = Math.max(0, Math.min(this.delayMs, this.since + this.maxWaitMs - now));
    this.timer = this.setTimer(() => this.flush(), wait);
  }

  // 待たずに今すぐ書く
  flush(): Promise<void> {
    if (this.timer !== undefined) this.clearTimer(this.timer);
    this.timer = undefined;
    this.since = null;
    if (this.disposed) return this.chain;
    this.chain = this.chain.then(() => this.save()).catch(() => {});
    return this.chain;
  }

  dispose() {
    this.disposed = true;
    if (this.timer !== undefined) this.clearTimer(this.timer);
    this.timer = undefined;
    this.since = null;
  }
}
