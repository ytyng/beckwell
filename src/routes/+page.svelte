<script lang="ts">
  import { onMount, onDestroy, tick, untrack } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import { listen, type UnlistenFn } from '@tauri-apps/api/event';
  import { currentMonitor, getCurrentWindow, PhysicalPosition, PhysicalSize } from '@tauri-apps/api/window';
  import { TerminalSession, TERMINAL_BG_COLOR } from '$lib/terminal-session';
  import { showWindowAfterFirstPaint } from '$lib/show-window';
  import ChatTab from '$lib/ChatTab.svelte';
  import SideTerminal from '$lib/SideTerminal.svelte';
  import TerminalIcon from '$lib/TerminalIcon.svelte';
  import { clampPaneWidth, planSidePane, restoredWindow, splitPaneWidth, type Rect } from '$lib/side-terminal';
  import { quotePath } from '$lib/chat/attachments';
  import NewTab from '$lib/NewTab.svelte';
  import SettingsModal from '$lib/SettingsModal.svelte';
  import AboutModal from '$lib/AboutModal.svelte';
  import LicensesModal from '$lib/LicensesModal.svelte';
  import CloseTabConfirm from '$lib/CloseTabConfirm.svelte';
  import TabTooltip from '$lib/TabTooltip.svelte';
  import { tabDrag } from '$lib/tab-drag';
  import { moveTab } from '$lib/tab-order';
  import { CHAT_AGENTS, DEFAULT_TAB_SPEC, isChatAgent, LOCAL_TARGET, normalizeTabSpec, type Agent, type TabSpec, type TargetInfo } from '$lib/tab-spec';
  import { normalizeUserSummary, normalizeUserTitle, tabClasses, tabDotClasses, tabHoverTitle, tabIndicatorLabel, tabLabel, tabNameOverride, tabNumberClasses, tabSummaryOverride, tabSummaryTitle, tabTitle, USER_TITLE_MAX_LENGTH, WAITING_BADGE } from '$lib/tab-bar';
  import { CONTENT_LINES, TabSummarizer, type TabSummaryConfig } from '$lib/tab-summary';
  import { needsTargetConfig, parseSavedState, restorableTabs, SaveScheduler, serializeState, TAB_STATE_VERSION, type SavedChatTab, type SavedSide, type SavedTab } from '$lib/tab-state';
  import type { ChatAgent } from '$lib/chat';
  import { draftStorageKey, DRAFT_STORAGE_KEY, emptyDraftStore, hasDraft, loadDraftStore, newDraftId, pushClosedDraft, reconcileDrafts, saveDraftStore, serializeDraftStore, takeClosedDraft, withOpenDrafts, type DraftStore } from '$lib/chat/drafts';
  import type { TransferNote } from '$lib/chat/transfer';
  import type { AgentState } from '$lib/chat/waiting';
  import { mergeLoadedSessionSummaries, preferUserNaming, toSavedSessionSummaries, withSavedSessionSummary, type SavedSessionSummary } from '$lib/chat/session-summaries';

  // launcher: 何を開くかを選ぶ画面 / chat: Claude Code と JSON でやりとりするチャット / terminal: xterm のシェル
  type TabKind = 'launcher' | 'chat' | 'terminal';
  // agent はチャットタブで起動するエージェント (ほかの種類のタブでは使わない)。
  // presetMessage はチャットタブの入力欄に最初から入れておく文字 (コマンドラインの --preset-message)
  // agentState はチャットタブのエージェントの状態 (タブバーのインジケーターと色)。保存しない
  // resume / notes は別の接続先から移してきたチャットタブが、続きから始めるセッションの ID と最初に出す注記
  // side はタブの右に開いたサブターミナル (shellId は start_shell の ID、width は区画の幅)。開いているかはタブごと
  type SideInfo = { shellId: number; generation: number; cwd: string | null; width: number };
  // autoTitle / summary は LLM が付けたタブ名と要約 (config.yaml の tabSummary。tab-summary.ts)。名前があれば title の代わりに出す。
  // userTitle は利用者がタブのダブルクリックで付けた名前 (CYBERNEURA-DEV-1512)。autoTitle より優先し、自動では書き換えない。
  // コマンドラインの --title もここに入る。userSummary は --summary で指定した要約で、summary より優先し、自動では書き換えない
  // draftId はチャットタブの下書きの記録 (chat/drafts.ts) の ID。
  // attach は開き直したチャットタブが最初に繋ぐ永続セッションの ID。terminalAgent はターミナルタブが起動したもの (開き直す時に使う)
  // submitMessage は開いた後に自動で送る文字 (--submit)。開き直した時に二重に送らないよう、tabs.json には書かない
  type TabInfo = { id: number; title: string; kind: TabKind; target: string; agent: ChatAgent; presetMessage?: string; submitMessage?: string; cwd?: string; agentState?: AgentState; resume?: string; attach?: string; notes?: TransferNote[]; model?: string; persistent?: boolean; side?: SideInfo; autoTitle?: string; userTitle?: string; summary?: string; userSummary?: string; terminalAgent?: Agent; draftId?: string };
  // コマンドラインから開くよう求められたタブ (Rust の cli::TabRequest)
  type CliTabRequest = TabSpec & { message: string | null; submit: boolean; cwd: string | null; title: string | null; summary: string | null };
  // startPromise: start_shell が登録を終える前に close_shell を送ると空振りして孤児 PTY が残るため、閉じる時に待つ
  type TerminalResources = { terminal: TerminalSession; editorSession: any; startPromise: Promise<void> };

  // メニューのアクセラレータは macOS とそれ以外で違う (Rust の build_menu)
  const isMac = typeof navigator !== 'undefined' && /Mac|iPhone|iPad/.test(navigator.platform);

  let terminalHost: HTMLDivElement;
  // タブの中身を置く左の列 (サブターミナルを除いた幅)
  let mainElement: HTMLDivElement;
  let editorElement: HTMLDivElement;
  let ace: any;
  let editor: any;
  // ターミナルタブが前面に無い間、入力エリアに差しておく空のセッション (閉じたタブのセッションを参照させない)
  let idleEditorSession: any;

  let tabs = $state<TabInfo[]>([]);
  // タブの中身 (チャットタブ・新規タブの画面・サブターミナル) を置く順。タブバーの並びではなく ID の順にする。
  // 並べ替えで要素が DOM の中を動くと、WebKit は入力欄のフォーカスと会話のスクロール位置を捨てる。
  // 新しいタブの ID は常に最大なので、足しても既にある要素は動かない
  const contentTabs = $derived([...tabs].sort((a, b) => a.id - b.id));
  /// Settings 画面 (アプリのメニューの Settings…、Cmd+,。CYBERNEURA-DEV-1302)
  let showSettings = $state(false);
  let showAbout = $state(false);
  // Third-Party Licenses in the app menu (THIRD-PARTY-NOTICES.txt). Treated like the About screen
  let showLicenses = $state(false);
  // 書きかけの文字が残っているチャットタブを閉じる前の確認 (CYBERNEURA-DEV-1368)。id は閉じようとしているタブ
  // unsaved は、下書きを記録に書けなかった (localStorage を使えない・容量超過) ので、それを知らせて確かめ直している間
  let closeConfirm = $state<{ id: number; unsaved?: boolean } | null>(null);
  // 接続先ごとのアバター (img の src。URL か data URL)。タブを開くたびに読み直す (config.yaml の変更を拾う)。
  // 読み込みに失敗した src は brokenAvatars に入れ、そのタブは名前の表示に戻す
  let avatars = $state<Record<string, string | null>>({});
  let brokenAvatars = $state<Record<string, true>>({});
  let activeTabId = $state<number | null>(null);
  const activeTab = $derived(tabs.find((t) => t.id === activeTabId));
  const activeSummary = $derived(tabSummaryOverride(activeTab?.userSummary, activeTab?.summary));
  // ACE・イベント購読・reset_shells / agent_reset が終わるまでタブを作らせない
  let ready = $state(false);
  let destroyed = false;
  // reset_shells の戻り値で初期化する
  let nextTabId = 1;
  let shellGeneration = 0;
  // agent_reset の戻り値で初期化する
  let nextAgentProcessId = 1;
  let agentGeneration = $state(0);
  // xterm や ACE のインスタンスは Svelte のプロキシに入れないよう、状態とは別に持つ
  const terminalResources = new Map<number, TerminalResources>();
  // チャットタブのコンポーネント (ファイルのドロップを渡す先)
  const chatTabs: Record<number, ChatTab | undefined> = {};
  const newTabs: Record<number, NewTab | undefined> = {};
  const unlisteners: UnlistenFn[] = [];
  // タブ名と要約の自動生成。設定で有効な時だけ作る (起動時に 1 回読む)
  let summaryConfig = $state<TabSummaryConfig | null>(null);
  // 要約をタブバーの下の欄に出しているか。起動時は config.yaml の tabSummary.display で決まり、
  // チャットタブの ⋮ メニューでこの起動の間だけ切り替えられる (config.yaml は書き換えない)。
  // 隠している間は、要約はタブのホバーの説明に出す
  let summaryBar = $state(false);
  // 欄を実際に出しているか。tabSummary が無効なら欄は出さないので、コマンドラインで指定した要約はホバーの説明に出す
  const summaryBarShown = $derived((summaryConfig?.enabled ?? false) && summaryBar);
  let summarizer: TabSummarizer | null = null;
  // チャットタブに付いたタブ名と要約を、セッション ID ごとに覚えたもの (session-summaries.json)。
  // 続きから始めるセッションの一覧に出す。tabSummary を無効にした後も、前に覚えたものは出す
  let sessionSummaries = $state.raw(new Map<string, SavedSessionSummary>());
  // 開き直すためのタブの状態 (tab-state.ts)。変わるたびに間引いて書く。保存したタブを開き直している途中は書かない
  const saver = new SaveScheduler(saveTabState);
  // 設定の restoreTabs。無効なら読まないだけでなく書きもしない (前に書いた tabs.json を残す)
  let restoreEnabled = true;
  // 設定を読めなかった起動で、保存したタブに接続先の設定が要るものがあった。この起動では書かない
  // (リモートのタブは開けずに消えるので、書くと tabs.json から落ちる。設定を直して起動し直せば前の状態から開き直せる)
  let saveSuspended = false;
  let restoring = false;
  let lastSavedState = '';
  // チャットタブの下書きの記録 (chat/drafts.ts。localStorage)。tabs.json と違って、restoreTabs: false でも書き、
  // タブを閉じた後も接続先ごとに残す
  let draftStore: DraftStore = emptyDraftStore();
  let lastDraftStore = '';
  // 記録のキー。設定ファイルごとに分ける (起動時に設定ファイルのパスを読んで決める)
  let draftKey = DRAFT_STORAGE_KEY;
  // 設定を読めない時の接続先 (ローカルは常に使える)
  const LOCAL_ONLY: TargetInfo[] = [{ name: LOCAL_TARGET, kind: 'local', agents: CHAT_AGENTS, skipPermissions: false }];

  // 購読完了を待つ間に破棄されていたら、その場で解除する
  async function subscribe(listening: Promise<UnlistenFn>) {
    const unlisten = await listening;
    if (destroyed) unlisten();
    else unlisteners.push(unlisten);
  }

  // タブを末尾に足す。replaceId があれば、そのタブ (選ぶ画面) があった位置に入れ替える
  async function loadAvatar(target: string) {
    if (target === LOCAL_TARGET) return;
    try {
      const src = await invoke<string | null>('target_avatar', { target });
      // 前に読み込みに失敗した src も、タブを開き直したら試し直す (一時的な通信の失敗で出なくなったままにしない)
      if (src) delete brokenAvatars[src];
      avatars[target] = src;
    } catch (e) {
      console.warn(`avatar of ${target}:`, e);
      avatars[target] = null;
    }
  }

  // タブバーと会話の先頭に出すアバター。読めていない・壊れている時は undefined
  function avatarOf(tab: TabInfo): string | undefined {
    if (tab.kind === 'launcher') return undefined;
    const src = avatars[tab.target];
    return src && !brokenAvatars[src] ? src : undefined;
  }

  function addTab(tab: TabInfo, replaceId?: number) {
    if (tab.kind !== 'launcher') void loadAvatar(tab.target);
    const index = replaceId === undefined ? -1 : tabs.findIndex((t) => t.id === replaceId);
    if (index === -1) tabs.push(tab);
    else tabs.splice(index, 1, tab);
    if (replaceId !== undefined) summarizer?.untrack(replaceId);
    // 入れ替えたタブ (Move… の元のタブ) のサブターミナルは破棄されるので、それで広げたウィンドウを戻す
    if (replaceId !== undefined) void restoreWidening(replaceId);
    activateTab(tab.id);
  }

  function draftStorage(): Storage | undefined {
    try {
      return window.localStorage;
    } catch {
      return undefined;
    }
  }

  // 下書きの記録を差し替えて書く。前回と同じなら書かない (チャットタブの onStateChange はストリーミング中も呼ばれる)
  // 書けたか (前回と同じで書く必要が無かった時を含む) を返す。書けなくても、この起動の間はメモリに持っている
  function commitDraftStore(next: DraftStore): boolean {
    draftStore = next;
    const text = serializeDraftStore(next);
    if (text === lastDraftStore) return true;
    if (!saveDraftStore(draftStorage(), next, draftKey)) return false;
    lastDraftStore = text;
    return true;
  }

  // チャットタブの入力欄の今の文字。まだ画面ができていないタブは、開く時に渡した文字
  function chatDraft(tab: TabInfo): string | undefined {
    const chat = chatTabs[tab.id];
    return chat ? chat.draftText() : tab.presetMessage;
  }

  // 開いているチャットタブの下書きを記録する。tabs.json のような間引きはせず、変わるたびにすぐ書く
  // (落ちた時に失う分を減らす。localStorage への書き込みは同期で軽い)
  function syncOpenDrafts() {
    if (!ready || destroyed) return;
    commitDraftStore(withOpenDrafts(draftStore, tabs.filter((t) => t.kind === 'chat').map((t) => ({ id: t.draftId ?? '', target: t.target, text: chatDraft(t) }))));
  }

  // その接続先で、下書きを残したまま閉じたタブがあれば、その文字を取り出す (新規タブの画面と起動時のタブで使う。
  // コマンドラインから開くタブには入れない: スクリプトから使った時に結果が変わらないように)。
  // 取り出した文字は開くタブの presetMessage になり、次の syncOpenDrafts で open の側に書かれる
  function takeDraftFor(spec: TabSpec): string | undefined {
    if (!ready || spec.mode !== 'chat') return undefined;
    const taken = takeClosedDraft(draftStore, spec.target);
    draftStore = taken.store;
    return taken.text;
  }

  function createLauncherTab(): number | undefined {
    if (!ready) return;
    const id = nextTabId++;
    addTab({ id, title: 'New Tab', kind: 'launcher', target: LOCAL_TARGET, agent: 'claude' });
    return id;
  }

  function openTab(spec: TabSpec, replaceId?: number, message?: string, cwd?: string): number | undefined {
    if (spec.mode === 'chat') {
      const agent = isChatAgent(spec.agent) ? spec.agent : 'claude';
      return createChatTab(spec.target, agent, replaceId, message, cwd, undefined, undefined, undefined, spec.persistent);
    }
    return createTerminalTab(spec.target, spec.agent, replaceId, message, cwd);
  }

  function createChatTab(target: string, agent: ChatAgent, replaceId?: number, presetMessage?: string, cwd?: string, resume?: string, notes?: TransferNote[], model?: string, persistent?: boolean, attach?: string, draftId: string = newDraftId()): number | undefined {
    if (!ready) return;
    const id = nextTabId++;
    addTab({ id, title: target === LOCAL_TARGET ? `Chat ${id}` : target, kind: 'chat', target, agent, presetMessage, cwd, resume, attach, notes, model, persistent, draftId }, replaceId);
    summarizer?.track(id, () => chatTabs[id]?.summaryText() ?? '', () => !(chatTabs[id]?.isBusy() ?? false), () => chatTabs[id]?.sessionKey() ?? null);
    return id;
  }

  // Move… でセッションを別の接続先へ移した時は、同じ会話の続きなので利用者が付けた名前と要約を引き継ぐ
  function moveChatTab(from: TabInfo, move: { target: string; cwd: string; resume: string; notes: TransferNote[]; message: string; model: string }) {
    const { userTitle, userSummary } = from;
    const id = createChatTab(move.target, 'claude', from.id, move.message, move.cwd || undefined, move.resume, move.notes, move.model);
    const info = tabs.find((t) => t.id === id);
    if (info && userTitle) info.userTitle = userTitle;
    if (info && userSummary) info.userSummary = userSummary;
  }

  function createTerminalTab(target: string = LOCAL_TARGET, agent: Agent = 'shell', replaceId?: number, presetMessage = '', cwd?: string): number | undefined {
    if (!ready) return;
    const id = nextTabId++;
    const terminal = new TerminalSession(id, terminalHost);

    // 入力エリアの下書きと undo 履歴をタブごとに分ける
    const editorSession = ace.createEditSession(presetMessage, 'ace/mode/markdown');
    editorSession.setUseWrapMode(true);
    // 下書きも開き直した時に戻すので、変わったら保存を予約する
    editorSession.on('change', () => saver.schedule());

    // xterm の open (モジュール読み込み) を待たずに Rust へ起動を投げる。
    // open 前に届いた出力は TerminalSession が溜めておく
    const startPromise = terminal.start(shellGeneration, target, agent, cwd);
    terminalResources.set(id, { terminal, editorSession, startPromise });
    // ID は単調増加なので、閉じたタブの番号が再利用されず表示名が重複しない
    // cwd はサブターミナルを開く時に使う (シェルが今いるディレクトリを読めない時)
    addTab({ id, title: target === LOCAL_TARGET ? `Tab ${id}` : target, kind: 'terminal', target, agent: 'claude', cwd, terminalAgent: agent }, replaceId);
    summarizer?.track(id, () => terminal.recentText(CONTENT_LINES));
    void openTerminal(id, terminal, startPromise);
    return id;
  }

  async function openTerminal(id: number, terminal: TerminalSession, startPromise: Promise<void>) {
    try {
      await terminal.open({
        onTitleChange: (title) => setTabTitle(id, title),
        // 出力のたびに保存を予約するのは、シェルの中の cd を拾うため (保存する時に今のディレクトリを読む)
        onOutput: () => {
          summarizer?.touch(id);
          saver.schedule();
        },
      });
      if (destroyed) {
        // 破棄後なので UI は無い。起動したシェルだけ片付ける
        startPromise.catch(() => {}).then(() => invoke('close_shell', { id }));
        return;
      }
      await startPromise;
    } catch (e) {
      console.error('Failed to start shell:', e);
      removeTab(id);
      // 登録まで済んでから失敗した場合に備えて、Rust 側も片付ける (未登録なら何もしない)
      startPromise.catch(() => {}).then(() => invoke('close_shell', { id }));
    }
  }

  async function windowRect(): Promise<Rect> {
    const appWindow = getCurrentWindow();
    const [position, size] = await Promise.all([appWindow.outerPosition(), appWindow.outerSize()]);
    return { x: position.x, y: position.y, width: size.width, height: size.height };
  }

  // ウィンドウの外寸 (タイトルバーを含む) を rect にする。setSize は内寸を取るので、外寸との差を引いて渡す。
  // 縮める時は先に縮めてから動かす (広いまま動かすと画面の外にはみ出し、OS に位置を寄せられる)
  async function setWindowRect(rect: Rect) {
    const appWindow = getCurrentWindow();
    const [outer, inner] = await Promise.all([appWindow.outerSize(), appWindow.innerSize()]);
    const move = () => appWindow.setPosition(new PhysicalPosition(rect.x, rect.y));
    const resize = () => appWindow.setSize(new PhysicalSize(rect.width - (outer.width - inner.width), rect.height - (outer.height - inner.height)));
    if (rect.width < outer.width) {
      await resize();
      await move();
    } else {
      await move();
      await resize();
    }
  }

  // ウィンドウを広げる処理と戻す処理は、この列で 1 つずつ行う (別のタブから続けて開いた時や、閉じてすぐ開いた時に、
  // 前の処理の途中のウィンドウの大きさを読んで、広げる・戻す先を誤らないように)
  let windowQueue: Promise<unknown> = Promise.resolve();
  function serializeWindow<T>(task: () => Promise<T>): Promise<T> {
    const next = windowQueue.catch(() => {}).then(task);
    windowQueue = next;
    return next;
  }

  // 開いている途中のタブ (ウィンドウを広げ終えるまで side を入れないので、二重に開かないよう別に覚える)
  const openingSide = new Set<number>();
  // サブターミナルのためにウィンドウを広げたタブと、広げる前と後のウィンドウ。広げるのは 1 つのタブぶんだけで、
  // 広げている間にほかのタブで開いた時は、広げずに分ける。広げたタブのサブターミナルを閉じた時 (タブごと閉じた時、
  // Move… で入れ替えた時も) に戻す
  let widening: { tabId: number; original: Rect; applied: Rect } | null = null;

  // タブの右にサブターミナルを開く (チャットタブとターミナルタブ)。cwd が undefined の時は、ターミナルタブの
  // シェルが今いるディレクトリ (ローカルだけ) か、開いた時のディレクトリ
  async function openSideTerminal(tabId: number, cwd?: string | null) {
    const tab = tabs.find((t) => t.id === tabId);
    if (!ready || !tab || tab.side || openingSide.has(tabId)) return;
    openingSide.add(tabId);
    const shellId = nextTabId++;
    let width = splitPaneWidth(mainElement.clientWidth);
    try {
      if (cwd === undefined) {
        cwd = (await invoke<string | null>('shell_cwd', { id: tabId }).catch(() => null)) ?? tab.cwd ?? null;
      }
      width = await serializeWindow(async () => {
        const contentWidth = mainElement.clientWidth;
        const appWindow = getCurrentWindow();
        const [original, monitor, scale, maximized, fullscreen] = await Promise.all([
          windowRect(),
          currentMonitor(),
          appWindow.scaleFactor(),
          appWindow.isMaximized(),
          appWindow.isFullscreen(),
        ]);
        // 最大化・全画面のウィンドウは広げられないので分ける
        if (widening || !monitor || maximized || fullscreen || !tabs.some((t) => t.id === tabId)) return splitPaneWidth(contentWidth);
        const { position, size } = monitor.workArea;
        const plan = planSidePane(original, { x: position.x, y: position.y, width: size.width, height: size.height }, contentWidth, scale);
        if (plan.kind === 'widen') {
          await setWindowRect(plan.window);
          // OS が大きさを調整することがあるので、実際の大きさを覚える
          widening = { tabId, original, applied: await windowRect() };
        }
        return plan.paneWidth;
      });
    } catch (e) {
      console.warn('Could not resize the window for the terminal:', e);
    } finally {
      openingSide.delete(tabId);
    }
    const latest = tabs.find((t) => t.id === tabId);
    if (!latest) {
      void restoreWidening(tabId);
      return;
    }
    latest.side = { shellId, generation: shellGeneration, cwd: cwd ?? null, width };
  }

  // tabId がウィンドウを広げたタブなら、ウィンドウを元に戻す (利用者が大きさを変えていれば戻さない)
  function restoreWidening(tabId: number): Promise<void> {
    return serializeWindow(async () => {
      if (widening?.tabId !== tabId) return;
      const { original, applied } = widening;
      widening = null;
      const next = restoredWindow(original, applied, await windowRect());
      if (next) await setWindowRect(next);
    }).catch((e) => console.warn('Could not restore the window size:', e));
  }

  function closeSideTerminal(tabId: number) {
    const tab = tabs.find((t) => t.id === tabId);
    if (!tab?.side) return;
    tab.side = undefined;
    void restoreWidening(tabId);
  }

  // 境をドラッグしてサブターミナルの幅を変える
  function startSideResize(event: PointerEvent, tabId: number) {
    const handle = event.currentTarget as HTMLElement;
    const row = handle.parentElement;
    if (!row) return;
    event.preventDefault();
    handle.setPointerCapture(event.pointerId);
    const bounds = row.getBoundingClientRect();
    const move = (e: PointerEvent) => {
      const tab = tabs.find((t) => t.id === tabId);
      if (tab?.side) tab.side.width = clampPaneWidth(bounds.right - e.clientX, bounds.width);
    };
    const end = () => {
      handle.removeEventListener('pointermove', move);
      handle.removeEventListener('pointerup', end);
      handle.removeEventListener('pointercancel', end);
    };
    handle.addEventListener('pointermove', move);
    handle.addEventListener('pointerup', end);
    handle.addEventListener('pointercancel', end);
  }

  function openCliRequest(request: CliTabRequest) {
    const message = request.message ?? undefined;
    const id = openTab(request, undefined, request.submit ? undefined : message, request.cwd ?? undefined);
    const info = tabs.find((t) => t.id === id);
    if (!info) return;
    if (request.submit) info.submitMessage = message;
    info.userTitle = normalizeUserTitle(request.title ?? '');
    info.userSummary = normalizeUserSummary(request.summary ?? '');
  }

  // 要求は Rust が溜めていて、取り出すと消える。通知 (cli_request) が何度届いても、同じタブを二重に開かない
  async function openPendingCliRequests() {
    const requests = await invoke<CliTabRequest[]>('take_cli_requests');
    if (!destroyed) requests.forEach(openCliRequest);
  }

  // タブ名の編集 (CYBERNEURA-DEV-1512)。タブをダブルクリックすると、タブの中に入力欄を出す。
  // Enter か入力欄から離れた時に確定し、Esc で取り消す。空にすると利用者の名前を外して自動の名前に戻す
  let renamingTabId = $state<number | null>(null);
  let renameValue = $state('');
  // 入力欄に最初に入れた文字。名前の無いタブで何も変えずに確定した時は、自動の名前を固定しない
  let renameInitial = '';
  // 入力欄の外を利用者が押した時刻。blur がそれによるものか、アプリがフォーカスを移したもの
  // (チャットタブの起動が終わった時に入力欄へ移す等) かを見分ける
  let renamePointerAt = 0;
  // 裏のタブにポインターを載せた時の吹き出し (TabTooltip.svelte、CYBERNEURA-DEV-1533)。
  // 前面のタブには出さない (要約は前面のタブを見ていれば分かる。前面のタブは従来の title 属性の説明)。
  // 名前の入力欄を出している間も出さない
  let hoveredTab = $state<{ id: number; element: HTMLElement } | null>(null);
  // タブをドラッグしている間は吹き出しを出さない (キャプチャ中もほかのタブに mouseenter が届くことがある)
  let tabDragging = $state(false);
  const tooltipTab = $derived(
    hoveredTab && !tabDragging && hoveredTab.id !== activeTabId && hoveredTab.id !== renamingTabId
      ? tabs.find((t) => t.id === hoveredTab!.id)
      : undefined,
  );
  // ほかのタブの名前や前面のタブが変わるとタブの幅が変わり、吹き出しが指す位置もずれるので、置き直すきっかけにする
  const tabBarLayoutKey = $derived(
    [activeTabId, ...tabs.map((t) => `${t.id}:${tabNameOverride(t.userTitle, t.autoTitle) ?? t.title}:${t.agentState ?? ''}`)].join('\u0000'),
  );
  /** タブの説明 (前面のタブの title 属性)。利用者が付けた名前は省略されても読めるよう先頭に出す */
  function tabHoverText(tab: TabInfo, hasAvatar: boolean): string {
    const hover = tabHoverTitle(tab.title, tab.target, hasAvatar);
    return tabTitle(tab.userTitle ? `${tab.userTitle}\n${hover}` : hover, tab.agentState === 'needs-answer');
  }
  /**
   * 吹き出しの見出し。タブバーに出ている名前 (利用者の名前か LLM の名前) を先頭に、元の題 (接続先付き) を次の行に出す。
   * title 属性 (tabHoverText) と違い LLM の名前も先頭に出すのは、裏のタブでは省略された名前を読むのが主な用途なため
   */
  function tabTooltipTitle(tab: TabInfo, hasAvatar: boolean): string {
    const hover = tabHoverTitle(tab.title, tab.target, hasAvatar);
    const name = tabNameOverride(tab.userTitle, tab.autoTitle);
    return tabTitle(name && name !== hover ? `${name}\n${hover}` : hover, tab.agentState === 'needs-answer');
  }
  function hideTabTooltip() {
    hoveredTab = null;
  }
  // 名前の編集中にドラッグが始まったら確定する (Chromium は押したボタンへフォーカスを移さず blur しないことがあり、
  // 編集中のタブが並べ替えで DOM の中を動くと、WebKit は blur を出さずにフォーカスだけ失う)
  function startTabDrag() {
    tabDragging = true;
    hoveredTab = null;
    finishRenameTab(true);
  }

  // タブを押すとフォーカスが外れる (WebKit は body へ、Chromium = Windows の WebView2 は押したボタンへ)。クリックなら
  // タブが前面になって入力欄が取り返すが、ドラッグでは前面にならないので、前面のタブの入力欄へ移す
  // (そのままだと打った文字が消え、Esc がチャットタブにタブの外のキーとして無視される)
  function endTabDrag() {
    tabDragging = false;
    const focused = document.activeElement;
    const lost = focused === null || focused === document.body || (focused instanceof HTMLElement && focused.closest('[data-tab-id]') !== null);
    if (lost && activeTabId !== null && !closeConfirm && !showSettings && !showAbout && !showLicenses) focusTabInput(activeTabId);
  }

  function startRenameTab(id: number) {
    const tab = tabs.find((t) => t.id === id);
    // 新規タブの画面は Open で別のタブに入れ替わり、保存もしないので名前を付けない
    if (!tab || tab.kind === 'launcher') return;
    renameValue = tab.userTitle ?? shownTitle(id);
    renameInitial = renameValue;
    renamingTabId = id;
  }

  // restoreFocus は Enter / Esc / Tab で終えた時だけ。外を押した時や、確認ダイアログなどがフォーカスを取った時は、
  // その先からフォーカスを奪わない
  function finishRenameTab(commit: boolean, restoreFocus = false) {
    const id = renamingTabId;
    if (id === null) return;
    renamingTabId = null;
    const tab = tabs.find((t) => t.id === id);
    if (commit && tab && (tab.userTitle !== undefined || renameValue !== renameInitial)) {
      const previous = tab.userTitle;
      tab.userTitle = normalizeUserTitle(renameValue);
      if (tab.kind === 'chat') {
        if (tab.userTitle) saveUserNamingToSession(tab.id);
        else if (previous) clearUserTitleFromSession(tab.id, previous);
      }
    }
    // 編集の前に使っていたタブの入力欄へ戻す (フォーカスが body に落ちると、キーがどのタブにも届かない)
    if (restoreFocus && id === activeTabId) focusTabInput(id);
  }

  // 前面のタブの入力欄 (チャットタブの入力欄、新規タブの画面、ターミナルの入力エリア) へフォーカスを移す。
  // 前面になったばかりのタブはまだ隠れていてフォーカスできないが、その時はタブ自身が前面になった時にフォーカスする
  function focusTabInput(id: number) {
    const tab = tabs.find((t) => t.id === id);
    if (tab?.kind === 'chat') chatTabs[id]?.focusInput();
    else if (tab?.kind === 'launcher') newTabs[id]?.focus();
    else if (tab?.kind === 'terminal') editor?.focus();
  }


  // 続きから始めるセッションの一覧にも、利用者が付けた名前と指定した要約をすぐ出す (要約の生成を待たない。
  // tabSummary が無効でも出す)。指定した要約が無ければ、覚えている要約を残す。名前が無く要約だけの時は空の名前で書く
  // (前の名前が残る)。最初のメッセージの前はセッション ID が無いので書けず、チャットタブの onStateChange のたびに
  // 呼び直す (ID ができた時・/clear で替わった時に書く)。同じ ID と名前と要約は二度書かない
  const sessionTitleSaved = new Map<number, string>();
  function saveUserNamingToSession(id: number) {
    const tab = tabs.find((t) => t.id === id);
    if (!tab || (!tab.userTitle && !tab.userSummary)) return;
    const key = chatTabs[id]?.sessionKey();
    if (!key) return;
    const title = tab.userTitle ?? '';
    const mark = `${key}\n${title}\n${tab.userSummary ?? ''}`;
    if (sessionTitleSaved.get(id) === mark) return;
    sessionTitleSaved.set(id, mark);
    const summary = tab.userSummary ?? sessionSummaries.get(key)?.summary ?? tab.summary ?? '';
    sessionSummaries = withSavedSessionSummary(sessionSummaries, key, { title, summary }, Date.now() / 1000);
    invoke('session_summary_save', { sessionId: key, title, summary }).catch((e) => console.warn('session summary:', e));
  }

  // 名前を外した時は、セッションの一覧に書いた利用者の名前も外す (LLM の名前があればそれに戻す)。
  // 一覧の名前が利用者の名前のままの時だけ (その後に別のタブの要約で書き換わっていれば触らない)
  function clearUserTitleFromSession(id: number, previous: string) {
    sessionTitleSaved.delete(id);
    const key = chatTabs[id]?.sessionKey();
    if (!key || sessionSummaries.get(key)?.title !== previous) return;
    const title = tabs.find((t) => t.id === id)?.autoTitle ?? '';
    const summary = sessionSummaries.get(key)?.summary ?? '';
    sessionSummaries = withSavedSessionSummary(sessionSummaries, key, { title, summary }, Date.now() / 1000, true);
    invoke('session_summary_save', { sessionId: key, title, summary, replaceTitle: true }).catch((e) => console.warn('session summary:', e));
  }

  function focusAndSelect(node: HTMLInputElement) {
    node.focus();
    node.select();
    const onPointerDown = (event: PointerEvent) => {
      if (event.target !== node) renamePointerAt = Date.now();
    };
    window.addEventListener('pointerdown', onPointerDown, true);
    return { destroy: () => window.removeEventListener('pointerdown', onPointerDown, true) };
  }

  // 入力欄から離れた時。利用者が外を押した・ウインドウを離れた時は確定する。チャットタブの起動が終わった時のように、
  // アプリが入力欄 (ACE) へ勝手にフォーカスを移した時だけは、名前の入力欄に戻して続けさせる (入力の途中の名前を確定しない)。
  // それ以外 (閉じる確認や Settings など、ダイアログがフォーカスを取った時) は確定して、ダイアログに任せる
  // (戻すとダイアログが取り返し、フォーカスの奪い合いが続く)
  function onRenameBlur(node: HTMLInputElement) {
    if (renamingTabId === null) return;
    if (Date.now() - renamePointerAt < 1000 || !document.hasFocus()) {
      finishRenameTab(true);
      return;
    }
    setTimeout(() => {
      if (renamingTabId === null || !node.isConnected) return;
      const focused = document.activeElement;
      if (renamingTabId === activeTabId && focused instanceof Element && focused.closest('.ace_editor')) node.focus();
      else finishRenameTab(true);
    }, 0);
  }

  function setTabTitle(id: number, title: string) {
    const tab = tabs.find((t) => t.id === id);
    if (tab) tab.title = title;
  }

  // タブバーに出している名前 (他のタブと重ならない名前を作らせるために渡す)
  function shownTitle(id: number): string {
    const tab = tabs.find((t) => t.id === id);
    return tab ? (tabNameOverride(tab.userTitle, tab.autoTitle) ?? tab.title) : '';
  }

  function setupSummarizer(config: TabSummaryConfig) {
    summaryConfig = config;
    summaryBar = config.display === 'bar';
    if (!config.enabled) return;
    summarizer = new TabSummarizer({
      intervalMs: config.intervalSeconds * 1000,
      generate: (content, otherTitles) => invoke<{ title: string; summary: string }>('tab_summary_generate', { content, otherTitles }),
      title: shownTitle,
      apply: (id, result) => {
        const tab = tabs.find((t) => t.id === id);
        if (!tab) return;
        if (result.title) tab.autoTitle = result.title;
        tab.summary = result.summary;
        // セッション ID は中身を取った時点のもの (生成を待つ間の /clear や別のセッションへの切り替えで取り違えない)
        if (!result.error && result.key) {
          // 利用者が名前や要約を指定したタブは、続きから始めるセッションの一覧にもそれを出す (LLM のもので上書きしない)
          const saved = preferUserNaming(result, tab);
          sessionSummaries = withSavedSessionSummary(sessionSummaries, result.key, saved, Date.now() / 1000);
          invoke('session_summary_save', { sessionId: result.key, title: saved.title ?? '', summary: saved.summary }).catch((e) => console.warn('session summary:', e));
        }
      },
      onError: (error) => console.warn('tab summary:', error),
    });
  }

  function setTabAgentState(id: number, state: AgentState) {
    const tab = tabs.find((t) => t.id === id);
    if (tab && tab.agentState !== state) tab.agentState = state;
  }

  // タブの並びや前面のタブ、開き直す時に使う項目が変わったら保存を予約する (返事待ちの印などは保存しない)
  $effect(() => {
    void tabs.map((t) => [t.id, t.kind, t.target, t.cwd, t.autoTitle, t.userTitle, t.summary, t.userSummary, t.side?.cwd]);
    void activeTabId;
    untrack(() => {
      saver.schedule();
      syncOpenDrafts();
    });
  });

  // 確認を出している間にタブが切り替わったら (メニューやほかのタブのクリック)、確認を取り下げる
  $effect(() => {
    if (closeConfirm && activeTabId !== closeConfirm.id) closeConfirm = null;
  });

  // 開き直すために保存するタブ 1 つぶんの状態。まだ画面ができていないチャットタブは、開く時に渡した値をそのまま書く
  async function snapshotTab(tab: TabInfo): Promise<SavedTab> {
    const side: SavedSide | undefined = tab.side ? { cwd: tab.side.cwd } : undefined;
    if (tab.kind === 'launcher') return { kind: 'launcher' };
    if (tab.kind === 'terminal') {
      // ローカルはシェルが今いるディレクトリ (cd した先)。読めない時とリモートは開いた時の指定
      const current = tab.target === LOCAL_TARGET ? await invoke<string | null>('shell_cwd', { id: tab.id }).catch(() => null) : null;
      const draft = terminalResources.get(tab.id)?.editorSession.getValue() || undefined;
      return { kind: 'terminal', target: tab.target, agent: tab.terminalAgent ?? 'shell', cwd: current ?? tab.cwd, draft, autoTitle: tab.autoTitle, userTitle: tab.userTitle, summary: tab.summary, userSummary: tab.userSummary, side };
    }
    const snapshot = chatTabs[tab.id]?.snapshot();
    return {
      kind: 'chat',
      target: tab.target,
      agent: tab.agent,
      cwd: snapshot ? snapshot.cwd || undefined : tab.cwd,
      resume: snapshot ? snapshot.resume ?? undefined : tab.resume,
      persistent: tab.persistent || undefined,
      attach: snapshot ? snapshot.attach ?? undefined : tab.attach,
      model: snapshot ? snapshot.model || undefined : tab.model,
      draft: snapshot ? snapshot.draft || undefined : tab.presetMessage,
      draftId: tab.draftId,
      autoTitle: tab.autoTitle,
      userTitle: tab.userTitle,
      summary: tab.summary,
      userSummary: tab.userSummary,
      side,
    };
  }

  // 開いているタブと前面のタブを書く (tab_state.rs)。前回と同じなら書かない。
  // 並びは始めに写しておき、読んでいる間にタブが増減しても、前面の位置と食い違わないようにする (変われば次の保存で直る)
  async function saveTabState() {
    if (!ready || !restoreEnabled || saveSuspended || restoring || destroyed) return;
    const current = [...tabs];
    const saved: SavedTab[] = [];
    for (const tab of current) saved.push(await snapshotTab(tab));
    if (destroyed) return;
    const activeIndex = current.findIndex((t) => t.id === activeTabId);
    const state = serializeState({ version: TAB_STATE_VERSION, active: activeIndex === -1 ? null : activeIndex, tabs: saved });
    if (state === lastSavedState) return;
    try {
      await invoke('tab_state_save', { state });
      lastSavedState = state;
    } catch (e) {
      console.warn('tab state:', e);
    }
  }

  // 前回の終了時のタブを開き直す。全部開き終えるまで保存しない (途中の状態で上書きしないため)。
  // サブターミナルは、タブを全部開いてから順に開く (ウィンドウを広げるのは 1 つのタブぶんだけ)
  async function restoreTabs(saved: SavedTab[], active: number | null) {
    restoring = true;
    try {
      const opened: { id: number | undefined; side?: SavedSide }[] = saved.map((tab) => {
        if (tab.kind === 'launcher') return { id: createLauncherTab() };
        const id = tab.kind === 'terminal'
          ? createTerminalTab(tab.target, tab.agent, undefined, tab.draft, tab.cwd)
          : createChatTab(tab.target, tab.agent, undefined, tab.draft, tab.cwd, tab.resume, undefined, tab.model, tab.persistent, tab.attach, tab.draftId);
        const info = tabs.find((t) => t.id === id);
        if (info) {
          info.autoTitle = tab.autoTitle;
          info.userTitle = tab.userTitle;
          info.summary = tab.summary;
          info.userSummary = tab.userSummary;
        }
        return { id, side: tab.side };
      });
      const activeId = active === null ? undefined : opened[active]?.id;
      if (activeId !== undefined) activateTab(activeId);
      for (const { id, side } of opened) {
        if (id !== undefined && side && !destroyed) await openSideTerminal(id, side.cwd);
      }
    } finally {
      restoring = false;
    }
    saver.schedule();
  }

  function activateTab(id: number | null) {
    // 別のタブへ移ったら (Cmd+1〜9、Cmd+Shift+] など)、名前の編集を確定する。移った先の入力欄が取ったフォーカスを
    // アプリの勝手な移動と見て、名前の入力欄に戻してしまわないように
    if (renamingTabId !== null && renamingTabId !== id) finishRenameTab(true);
    if (activeTabId !== null && activeTabId !== id) {
      terminalResources.get(activeTabId)?.terminal.setActive(false);
    }
    activeTabId = id;

    // チャットタブは自分の入力欄を持ち、前面に出た時に自分でフォーカスする
    const next = id === null ? undefined : terminalResources.get(id);
    if (next) {
      next.terminal.setActive(true);
      editor.setSession(next.editorSession);
      editor.focus();
    } else {
      editor.setSession(idleEditorSession);
    }
  }

  // タブを閉じる操作 (Cmd+W、タブの ×)。チャットタブの入力欄に書きかけの文字があれば、閉じる前に確かめる
  function requestCloseTab(id: number) {
    // 名前を編集している途中なら先に確定する (閉じる確認がフォーカスを取る前に終えておく)
    finishRenameTab(true);
    const tab = tabs.find((t) => t.id === id);
    if (!tab) return;
    if (tab.kind === 'chat' && hasDraft(chatDraft(tab))) {
      // 裏のタブの × を押した時も、何を閉じようとしているかが見えるように前面に出す
      activateTab(id);
      closeConfirm = { id };
      return;
    }
    closeTab(id);
  }

  // 確認で「閉じる」を選んだ時。タブを取り除く前に下書きを記録に書き、書けなければ (localStorage を使えない・
  // 容量超過) 閉じずにそれを知らせる。もう一度選ばれたら閉じる (下書きはこの起動の間だけメモリに残る)
  function confirmCloseTab() {
    const pending = closeConfirm;
    if (!pending) return;
    const tab = tabs.find((t) => t.id === pending.id);
    if (tab?.kind === 'chat' && !pending.unsaved) {
      const draft = chatDraft(tab);
      const before = draftStore;
      if (hasDraft(draft) && !commitDraftStore(pushClosedDraft(draftStore, tab.target, draft, tab.draftId))) {
        // 書けなかった。まだ閉じていないので、メモリの記録も戻す (ここで Cancel された後に開くタブへ、
        // 開いたままのタブの下書きの写しを出さない)
        draftStore = before;
        closeConfirm = { id: pending.id, unsaved: true };
        return;
      }
    }
    closeConfirm = null;
    closeTab(pending.id);
  }

  function cancelCloseTab() {
    const id = closeConfirm?.id;
    closeConfirm = null;
    // 確認に移していたフォーカスを入力欄に戻す (そのまま続きを打てるように)。確認が画面から外れてから行う
    // (出ている間は、確認が外へ移ったフォーカスを取り戻す)
    // Settings / About の画面が出ている時は、その後ろの入力欄へは戻さない
    if (id !== undefined && !showSettings && !showAbout && !showLicenses) void tick().then(() => chatTabs[id]?.focusInput());
  }

  function closeTab(id: number) {
    // 閉じるチャットタブの書きかけの文字は、接続先ごとの記録に残す (removeTab の syncOpenDrafts がまとめて書く)
    const closing = tabs.find((t) => t.id === id);
    if (closing?.kind === 'chat') {
      const draft = chatDraft(closing);
      if (hasDraft(draft)) draftStore = pushClosedDraft(draftStore, closing.target, draft, closing.draftId);
    }
    const resources = terminalResources.get(id);
    removeTab(id);
    // チャットタブの claude は、コンポーネントが破棄される時に自分で止める
    resources?.startPromise
      .catch(() => {})
      .then(() => invoke('close_shell', { id }));
  }

  // シェル終了時 (Rust からの terminal_exit) とタブを閉じた時の両方から呼ばれる。
  // 最後のタブを取り除いた後は、タブが 1 つも無い状態になる (アプリは終了しない)
  function removeTab(id: number) {
    const index = tabs.findIndex((t) => t.id === id);
    if (index === -1) return;
    sessionTitleSaved.delete(id);

    tabs.splice(index, 1);
    summarizer?.untrack(id);
    void restoreWidening(id);
    const resources = terminalResources.get(id);
    terminalResources.delete(id);
    delete chatTabs[id];
    delete newTabs[id];

    if (activeTabId === id) {
      const neighbor = tabs[Math.min(index, tabs.length - 1)];
      activateTab(neighbor ? neighbor.id : null);
    }

    resources?.terminal.dispose();
    resources?.editorSession.destroy();
    syncOpenDrafts();
  }

  // タブバーのドラッグ。並べ替えは続けて起きないので、間引かずにすぐ保存する
  function reorderTab(sourceId: number, targetId: number, before: boolean) {
    const moved = moveTab(tabs, sourceId, targetId, before);
    if (!moved) return;
    tabs = moved;
    void saver.flush();
  }

  function activateRelativeTab(offset: number) {
    if (tabs.length === 0) return;
    const index = tabs.findIndex((t) => t.id === activeTabId);
    const nextIndex = (index + offset + tabs.length) % tabs.length;
    activateTab(tabs[nextIndex].id);
  }

  function handleMenuAction(action: string) {
    switch (action) {
      case 'new_tab':
        createLauncherTab();
        break;
      case 'new_terminal_tab':
        createTerminalTab();
        break;
      case 'close_tab':
        // About を出している間の Cmd+W は About を閉じる (後ろのタブを閉じて確認を重ねると、
        // 2 つの画面がフォーカスを取り合う)
        if (showAbout) {
          showAbout = false;
          break;
        }
        // Same for the Third-Party Licenses screen
        if (showLicenses) {
          showLicenses = false;
          break;
        }
        // 閉じるタブが無い時は、ウィンドウを閉じる操作と同じくアプリを隠す
        // 確認を出している間の Cmd+W では閉じない (押しっぱなしのキーリピートで確認を素通りさせない)
        if (closeConfirm) break;
        if (activeTabId !== null) requestCloseTab(activeTabId);
        else invoke('hide_app');
        break;
      case 'next_tab':
        activateRelativeTab(1);
        break;
      case 'prev_tab':
        activateRelativeTab(-1);
        break;
      case 'open_settings':
        // About / Third-Party Licenses only show text, so nothing is lost by closing them
        showAbout = false;
        showLicenses = false;
        showSettings = true;
        break;
      case 'open_about':
        // タブを閉じる確認を出している間は開かない (2 つの画面がフォーカスを取り合う)
        // An open Settings stays below (its unsaved edits are kept) with its keys suspended
        if (!closeConfirm) {
          showLicenses = false;
          showAbout = true;
        }
        break;
      case 'open_licenses':
        // Like About: not while the close confirmation is up, and only one of the two screens at a time
        if (!closeConfirm) {
          showAbout = false;
          showLicenses = true;
        }
        break;
    }
  }

  // Cmd+1〜8 で N 番目、Cmd+9 で最後のタブ (ブラウザと同じ)
  // xterm や ACE に渡る前に拾うため capture で登録する
  function handleTabShortcut(event: KeyboardEvent) {
    if (!(event.metaKey || event.ctrlKey) || event.shiftKey || event.altKey) return;
    if (!/^[1-9]$/.test(event.key)) return;

    const n = Number(event.key);
    const tab = n === 9 ? tabs[tabs.length - 1] : tabs[n - 1];
    if (!tab) return;

    event.preventDefault();
    event.stopPropagation();
    activateTab(tab.id);
  }

  function sendEditorContent() {
    if (activeTabId === null) return;
    const resources = terminalResources.get(activeTabId);
    if (!resources) return;

    const text = resources.editorSession.getValue();
    if (!text.trim()) return;

    // タブが切り替わっても送信元のタブに Enter を送り、そのタブの下書きを消す。
    // 下書きを消すのは Enter まで受け付けられた後で、かつ待っている間に編集されていない場合だけ
    resources.terminal
      .sendInput(text.trimEnd())
      .then(() => new Promise((resolve) => setTimeout(resolve, 200)))
      .then(() => resources.terminal.sendInput('\r'))
      .then(
        () => {
          if (resources.editorSession.getValue() === text) {
            resources.editorSession.setValue('');
          }
        },
        (e) => console.error('Failed to send input:', e),
      );
  }

  onMount(async () => {
    showWindowAfterFirstPaint();

    // ACE エディタの動的インポート
    ace = await import('ace-builds');
    await import('ace-builds/src-noconflict/mode-markdown');
    await import('ace-builds/src-noconflict/theme-monokai');
    await import('ace-builds/src-noconflict/ext-language_tools');
    await import('ace-builds/src-noconflict/keybinding-vscode');
    if (destroyed) return;

    // ACE エディタの初期化
    editor = ace.edit(editorElement);
    idleEditorSession = editor.getSession();
    editor.setTheme('ace/theme/monokai');
    editor.setKeyboardHandler('ace/keyboard/vscode');
    editor.setOptions({
      fontSize: '14px',
      showPrintMargin: false,
      enableBasicAutocompletion: true,
      enableLiveAutocompletion: false,
    });

    // ACE コマンドとして登録
    editor.commands.addCommand({
      name: 'sendInput',
      bindKey: { win: 'Ctrl-Enter', mac: 'Command-Enter' },
      exec: sendEditorContent,
    });

    // DOM イベントリスナーを追加 (Command+Enter の確実な検知のため)
    editorElement.addEventListener('keydown', function(event) {
      if (event.key === 'Enter' && (event.metaKey || event.ctrlKey) && !event.shiftKey && !event.altKey) {
        event.preventDefault();
        event.stopPropagation();
        sendEditorContent();
        return false;
      }
    }, true);

    window.addEventListener('keydown', handleTabShortcut, true);

    await subscribe(
      listen<{ id: number; data: string }>('terminal_output', (event) => {
        terminalResources.get(event.payload.id)?.terminal.write(event.payload.data);
      }),
    );
    await subscribe(
      listen<{ id: number; code: number | null }>('terminal_exit', (event) => {
        const { id, code } = event.payload;
        const tab = tabs.find((t) => t.id === id);
        // リモートへの接続に失敗すると、ssh / kubectl は理由を出力してすぐ終了する。
        // タブごと消すと読めないので、正常終了でない時は残して、閉じるのは利用者に任せる
        if (tab && tab.target !== LOCAL_TARGET && code !== 0) {
          terminalResources.get(id)?.terminal.write(`\r\n[process exited (code ${code ?? 'unknown'})]\r\n`);
          return;
        }
        removeTab(id);
      }),
    );
    await subscribe(
      listen<string>('menu_action', (event) => {
        handleMenuAction(event.payload);
      }),
    );
    // 準備が終わる前の要求は、準備が終わった時にまとめて開く
    await subscribe(
      listen('cli_request', () => {
        if (ready) openPendingCliRequests();
      }),
    );
    if (destroyed) return;

    const reset = await invoke<{ nextTabId: number; generation: number }>('reset_shells');
    const agentReset = await invoke<{ highestId: number; generation: number }>('agent_reset');
    if (destroyed) return;
    nextTabId = reset.nextTabId;
    shellGeneration = reset.generation;
    nextAgentProcessId = agentReset.highestId + 1;
    agentGeneration = agentReset.generation;
    // 設定の startupTab と、前回の終了時のタブを開き直すか。設定に無い接続先や、チャットで Shell のような
    // 開けない組み合わせは、開けるものに寄せる (開き直す時は、開けないタブは落とす)
    const settings = await invoke<{ tab: TabSpec | null; restoreTabs: boolean }>('get_startup_settings').catch(() => ({ tab: null, restoreTabs: true }));
    restoreEnabled = settings.restoreTabs;
    const targetList = await invoke<{ targets: TargetInfo[]; error: string | null }>('get_targets').catch((e) => ({ targets: LOCAL_ONLY, error: String(e) }));
    const savedState = restoreEnabled ? parseSavedState(await invoke<string | null>('tab_state_load').catch((e) => (console.warn('tab state:', e), null))) : null;
    // 設定を読めない時は、接続先が消えたのか読めないだけなのか分からないので、タブを落とさずそのまま開く
    // (チャットタブは起動の失敗を出して残る。ターミナルタブは起動に失敗すると取り除かれる)
    saveSuspended = Boolean(targetList.error) && savedState !== null && needsTargetConfig(savedState);
    if (saveSuspended) console.warn('tab state: not saving in this run because config.yaml could not be read:', targetList.error);
    const restorable = savedState ? (targetList.error ? { tabs: savedState.tabs, active: savedState.active, dropped: [] } : restorableTabs(savedState, targetList.targets)) : null;
    restorable?.dropped.forEach((tab) => console.warn('tab state: not restoring', tab));
    // コマンドラインでタブを指定して起動した時は、起動時のタブの代わりにそのタブを開く (開き直したタブの後ろに足す)
    const cliRequests = await invoke<CliTabRequest[]>('take_cli_requests');
    // タブを開く前に読む (開いたタブから追跡する)。読めなければ無効のまま
    const tabSummary = await invoke<TabSummaryConfig>('get_tab_summary_config').catch(() => null);
    // 待たない (一覧は過去のセッションを読み終えてから出るので、たいていそれより先に届く)。届く前に覚えたものを優先する
    invoke<Record<string, SavedSessionSummary>>('session_summaries_load').then(
      (loaded) => (sessionSummaries = mergeLoadedSessionSummaries(toSavedSessionSummaries(loaded), sessionSummaries)),
      (e) => console.warn('session summaries:', e),
    );
    if (destroyed) return;
    if (tabSummary) setupSummarizer(tabSummary);
    // 前回の起動で開いていたチャットタブの下書き (chat/drafts.ts の open) を、開き直すタブに戻す。tabs.json より
    // 新しいことがあるので、同じタブのものはこちらを使う。戻す先の無いもの (restoreTabs: false、開けなかったタブ) は
    // 接続先ごとの記録へ回り、その接続先で次に開くチャットタブに出る
    const restoredTabs = restorable && restorable.tabs.length > 0 ? restorable.tabs : [];
    const restoredChats = restoredTabs.filter((tab): tab is SavedChatTab => tab.kind === 'chat');
    // この仕組みが入る前の tabs.json のタブには ID が無いので、ここで付ける
    const restoredDrafts = restoredChats.map((tab) => ({ id: (tab.draftId ??= newDraftId()), target: tab.target, draft: tab.draft }));
    // 記録は設定ファイルごとに分ける (読めない時は共通のキー)
    const configPath = await invoke<{ configPath: string }>('get_settings', { loadOverride: false }).then((view) => view?.configPath ?? null, () => null);
    if (destroyed) return;
    draftKey = draftStorageKey(configPath);
    const reconciled = reconcileDrafts(loadDraftStore(draftStorage(), draftKey), restoredDrafts);
    restoredChats.forEach((tab, index) => (tab.draft = reconciled.drafts[index]));
    commitDraftStore(reconciled.store);
    ready = true;
    if (restorable && restoredTabs.length > 0) await restoreTabs(restoredTabs, restorable.active);
    else if (cliRequests.length === 0) {
      const spec = settings.tab ? normalizeTabSpec(settings.tab, targetList.targets) : DEFAULT_TAB_SPEC;
      openTab(spec, undefined, takeDraftFor(spec));
    }
    if (destroyed) return;
    cliRequests.forEach(openCliRequest);
    // 取り出してから ready にするまでの間に届いた要求
    openPendingCliRequests();

    // ファイルドロップイベントのリスナーを設定
    await subscribe(
      getCurrentWindow().onDragDropEvent((event) => {
        if (event.payload.type === 'drop') {
          // ドロップされたファイルのパス配列を取得
          const paths = event.payload.paths;
          const chatTab = activeTabId === null ? undefined : chatTabs[activeTabId];
          if (chatTab) {
            // 画像は tmp に複製して印を入れる (ChatTab 側で判断する)
            void chatTab.insertPaths(paths);
            return;
          }

          const pathText = paths.map(quotePath).join(' ');
          // 入力エリアは、ターミナルタブが前面にある時だけそのタブの下書きを指している
          if (activeTabId === null || !terminalResources.has(activeTabId)) return;

          // ターミナルタブの入力エリアにファイルパスを挿入
          const currentValue = editor.getValue();
          if (currentValue.trim()) {
            // 既存のテキストがある場合は末尾に追加
            editor.setValue(currentValue + ' ' + pathText, -1);
          } else {
            // 空の場合は新規挿入
            editor.setValue(pathText, -1);
          }

          // カーソルを末尾に移動
          editor.navigateFileEnd();
        }
      }),
    );
  });

  onDestroy(() => {
    destroyed = true;
    ready = false;
    window.removeEventListener('keydown', handleTabShortcut, true);
    unlisteners.forEach((unlisten) => unlisten());
    summarizer?.dispose();
    saver.dispose();
    terminalResources.forEach(({ terminal, editorSession }) => {
      terminal.dispose();
      editorSession.destroy();
    });
    editor?.destroy();
  });
</script>

<!-- 吹き出しはタブを読むためのもの。キーを打つ・タブバーが横にスクロールする・ウィンドウを離れる時は消す
     (スクロールするとタブの位置がずれて、吹き出しが何も指さなくなる。scroll は泡立たないので document の capture で拾う) -->
<svelte:window onblur={hideTabTooltip} onresize={hideTabTooltip} onkeydowncapture={hideTabTooltip} />
<svelte:document onscrollcapture={hideTabTooltip} />

<svelte:head>
  <link
    rel="stylesheet"
    href="https://cdn.jsdelivr.net/npm/@xterm/xterm@5.5.0/css/xterm.css"
  />
</svelte:head>

<!-- 番号は、チャットタブのエージェントの状態を示す丸に載せる。番号の無いタブは丸だけ出す -->
{#snippet tabIndicator(tab: TabInfo, index: number)}
  {#if index < 9}
    <span
      class="shrink-0 {tabNumberClasses(tab.agentState)}"
      aria-label={tabIndicatorLabel(tab.agentState) ? `Tab ${index + 1}, ${tabIndicatorLabel(tab.agentState)}` : undefined}
    >{index + 1}</span>
  {:else if tabDotClasses(tab.agentState)}
    <span class="shrink-0 {tabDotClasses(tab.agentState)}" aria-label={tabIndicatorLabel(tab.agentState)}></span>
  {/if}
{/snippet}

<div class="flex flex-col h-screen w-screen">
  <div class="flex items-stretch h-8 shrink-0 bg-[#141414] border-b border-[#333] text-xs select-none">
    <div class="flex flex-1 min-w-0 overflow-x-auto" use:tabDrag={{ onMove: reorderTab, onStart: startTabDrag, onEnd: endTabDrag }}>
      {#each tabs as tab, index (tab.id)}
        {@const avatar = avatarOf(tab)}
        <!-- ポインターの出入りは吹き出し (TabTooltip) を出すためだけで、操作は中のボタンが受ける -->
        <!-- svelte-ignore a11y_no_static_element_interactions -->
        <div
          class="group relative touch-none flex items-center min-w-0 max-w-[200px] border-r border-[#333] cursor-default {tabClasses(tab.id === activeTabId, tab.agentState === 'needs-answer')}"
          data-tab-id={tab.id}
          style={tab.id === activeTabId ? `background-color: ${TERMINAL_BG_COLOR};` : ''}
          title={tab.id === activeTabId ? tabSummaryTitle(tabHoverText(tab, avatar !== undefined), summaryBarShown ? undefined : tabSummaryOverride(tab.userSummary, tab.summary)) : undefined}
          onmouseenter={(event) => (hoveredTab = { id: tab.id, element: event.currentTarget })}
          onmouseleave={() => {
            if (hoveredTab?.id === tab.id) hoveredTab = null;
          }}
          onmousedown={() => (hoveredTab = null)}
        >
          {#if renamingTabId === tab.id}
            <!-- タブ名の入力欄 (CYBERNEURA-DEV-1512)。キーはここで止め、タブや入力欄のショートカットに渡さない
                 (Cmd+1〜9 は window の capture で拾われるので、編集中も効く) -->
            <span class="shrink-0 flex items-center ps-3">{@render tabIndicator(tab, index)}</span>
            <input
              type="text"
              data-tab-no-drag
              class="min-w-0 w-[160px] h-5 ms-1.5 me-1 px-1 rounded bg-[#1e1e1e] border border-[#555] text-[#e5e5e5] text-xs focus:outline-none focus:border-[#888]"
              aria-label="Tab name"
              placeholder="Automatic name"
              maxlength={USER_TITLE_MAX_LENGTH * 2}
              bind:value={renameValue}
              use:focusAndSelect
              onkeydown={(event) => {
                event.stopPropagation();
                if (event.isComposing || event.keyCode === 229) return;
                if (event.key === 'Enter' || event.key === 'Tab') {
                  event.preventDefault();
                  finishRenameTab(true, true);
                } else if (event.key === 'Escape') {
                  event.preventDefault();
                  finishRenameTab(false, true);
                }
              }}
              onblur={(event) => onRenameBlur(event.currentTarget)}
            />
          {:else}
          <button
            type="button"
            class="flex items-center gap-1.5 min-w-0 h-full ps-3 pe-1"
            onclick={() => activateTab(tab.id)}
            ondblclick={() => startRenameTab(tab.id)}
          >
            {@render tabIndicator(tab, index)}
            {#if tab.kind === 'terminal'}
              <span class="shrink-0 font-mono text-[10px] text-[#666]">&gt;_</span>
            {/if}
            {#if avatar}
              <!-- 接続先の名前の代わりに出す。名前はホバーの説明 (親の title) に残す -->
              <img
                src={avatar}
                alt={tab.target}
                class="shrink-0 w-4 h-4 rounded-sm object-cover"
                referrerpolicy="no-referrer"
                draggable="false"
                onerror={() => (brokenAvatars[avatar] = true)}
              />
            {/if}
            {#if tabNameOverride(tab.userTitle, tab.autoTitle)}
              <span class="truncate">{tabNameOverride(tab.userTitle, tab.autoTitle)}</span>
            {:else if tabLabel(tab.title, tab.target, avatar !== undefined)}
              <span class="truncate">{tabLabel(tab.title, tab.target, avatar !== undefined)}</span>
            {/if}
            {#if tab.agentState === 'needs-answer'}
              <!-- 返事待ちのバッヂ。赤と緑の丸を色で見分けにくい時にも分かるよう、文字で示す。
                   タイトルの右に固定幅で置く (truncate の対象にしない) -->
              <span
                class="shrink-0 inline-flex items-center justify-center w-3.5 h-3.5 rounded-full bg-[#e7000b] text-white text-[9px] font-bold leading-none"
                aria-label="Waiting for your input"
              >{WAITING_BADGE}</span>
            {/if}
          </button>
          {/if}
          <button
            type="button"
            class="shrink-0 w-5 h-5 me-1 rounded text-[#777] hover:bg-[#333] hover:text-[#ddd] {tab.id === activeTabId ? '' : 'opacity-0 group-hover:opacity-100'}"
            aria-label="Close tab"
            data-tab-no-drag
            onclick={() => requestCloseTab(tab.id)}
          >×</button>
        </div>
      {/each}
    </div>
    <button
      type="button"
      class="shrink-0 w-8 text-base text-[#8a8a8a] hover:text-[#e5e5e5] hover:bg-[#1d1d1d]"
      aria-label="New tab"
      title={`New Tab (${isMac ? '⌘T' : 'Ctrl+Shift+T'})`}
      disabled={!ready}
      onclick={createLauncherTab}
    >+</button>
  </div>
  {#if tooltipTab && hoveredTab}
    <TabTooltip
      anchor={hoveredTab.element}
      title={tabTooltipTitle(tooltipTab, avatarOf(tooltipTab) !== undefined)}
      summary={tabSummaryOverride(tooltipTab.userSummary, tooltipTab.summary)}
      layoutKey={tabBarLayoutKey}
    />
  {/if}
  {#if summaryBarShown}
    <!-- 前面のタブの要約。3 行分の高さに固定し、要約の長さで高さを変えない (ターミナルの rows が動くため)。
         3 行に収まらない分は省略記号にして、ホバーで読む -->
    <div
      class="h-14 shrink-0 px-3 py-1 text-[11px] bg-[#141414] border-b border-[#333] select-text {activeSummary ? 'text-[#9a9a9a]' : 'text-[#555]'}"
      title={activeSummary ?? ''}
      aria-live="polite"
    >
      <div class="line-clamp-3 leading-4 wrap-anywhere">{activeSummary || 'No summary yet'}</div>
    </div>
  {/if}
  <!-- ターミナルと入力エリアは常に同じ大きさで置いたままにし、チャットタブと新規タブの画面はその上に重ねる。
       前面のタブの種類で入力エリアを出し入れすると、裏にあるターミナルの cols / rows が変わってしまう。
       重ねる側に z-index が要るのは、ACE のガター (z-index: 4) が上に透けて出るため -->
  <div class="flex flex-1 min-h-0">
    <div class="relative flex flex-col flex-1 min-w-0" bind:this={mainElement} data-annotate="tab-content">
      <div class="relative flex-1 overflow-hidden" style="background-color: {TERMINAL_BG_COLOR};" bind:this={terminalHost}></div>
      <div class="h-[100px] shrink-0 border-t border-[#444]" bind:this={editorElement}></div>
      {#if activeTab?.kind === 'terminal' && !activeTab.side}
        {@const tabId = activeTab.id}
        <!-- ターミナルタブにはヘッダーが無いので、サブターミナルを開くボタンを右上に重ねる (邪魔にならないよう半透明) -->
        <button
          type="button"
          class="absolute top-2 right-5 z-10 flex items-center justify-center w-8 h-7 rounded bg-[#333] text-[#eee] opacity-40 hover:opacity-100 transition-opacity"
          title="Open a terminal beside this one"
          aria-label="Open a terminal"
          onclick={() => openSideTerminal(tabId)}
          data-annotate="open-side-terminal"
        ><TerminalIcon /></button>
      {/if}
      {#each contentTabs as tab (tab.id)}
        {#if tab.kind === 'launcher'}
          <NewTab bind:this={newTabs[tab.id]} active={tab.id === activeTabId} onOpen={(spec) => openTab(spec, tab.id, takeDraftFor(spec))} />
        {:else if tab.kind === 'chat'}
          <ChatTab
            bind:this={chatTabs[tab.id]}
            active={tab.id === activeTabId}
            target={tab.target}
            avatar={avatarOf(tab)}
            agent={tab.agent}
            presetMessage={tab.presetMessage}
            initialSubmit={tab.submitMessage}
            initialCwd={tab.cwd}
            initialResume={tab.resume}
            initialAttach={tab.attach}
            initialNotes={tab.notes}
            initialModel={tab.model}
            persistent={tab.persistent ?? false}
            generation={agentGeneration}
            allocateProcessId={() => nextAgentProcessId++}
            onTitleChange={(title) => setTabTitle(tab.id, title)}
            onAgentStateChange={(state) => setTabAgentState(tab.id, state)}
            onActivity={() => summarizer?.touch(tab.id)}
            onStateChange={() => {
              saver.schedule();
              syncOpenDrafts();
              saveUserNamingToSession(tab.id);
            }}
            onMoveSession={(move) => moveChatTab(tab, move)}
            terminalOpen={tab.side !== undefined}
            onToggleTerminal={(cwd) => (tab.side ? closeSideTerminal(tab.id) : openSideTerminal(tab.id, cwd))}
            {summaryBar}
            summaryAvailable={summaryConfig?.enabled ?? false}
            onToggleSummaryBar={() => (summaryBar = !summaryBar)}
            {sessionSummaries}
          />
        {/if}
      {/each}
      {#if ready && tabs.length === 0}
        <!-- タブが 1 つも無い時は、新規タブの画面と同じものを出す (タブバーには何も出さない)。
             ここで Open したタブは末尾に足す -->
        <NewTab active={true} onOpen={(spec) => openTab(spec, undefined, takeDraftFor(spec))} />
      {/if}
    </div>
    {#if activeTab?.side}
      {@const tabId = activeTab.id}
      <!-- svelte-ignore a11y_no_static_element_interactions -->
      <div
        class="w-1 shrink-0 cursor-col-resize bg-[#333] hover:bg-[#666]"
        onpointerdown={(event) => startSideResize(event, tabId)}
        data-annotate="side-terminal-divider"
      ></div>
    {/if}
    <!-- 全タブのサブターミナルを置く列。幅は前面のタブのもの。裏のタブのサブターミナルは自分の幅のまま隠す
         (列の幅に合わせると、タブを切り替えるたびに cols が変わる) -->
    <div
      class="relative shrink-0 overflow-hidden"
      style:width="{activeTab?.side?.width ?? 0}px"
      style:max-width="calc(100% - 320px)"
    >
      {#each contentTabs as tab (tab.id)}
        {#if tab.side}
          <div
            class="absolute inset-y-0 left-0"
            style:width={tab.id === activeTabId ? '100%' : `${tab.side.width}px`}
            style:visibility={tab.id === activeTabId ? 'visible' : 'hidden'}
          >
            <SideTerminal
              id={tab.side.shellId}
              target={tab.target}
              cwd={tab.side.cwd}
              generation={tab.side.generation}
              active={tab.id === activeTabId}
              onClose={() => closeSideTerminal(tab.id)}
            />
          </div>
        {/if}
      {/each}
    </div>
  </div>
</div>

{#if showSettings}
  <SettingsModal onClose={() => (showSettings = false)} suspended={showAbout || showLicenses} />
{/if}

{#if showAbout}
  <AboutModal onClose={() => (showAbout = false)} restoreFocus={!showSettings} />
{/if}

{#if showLicenses}
  <LicensesModal onClose={() => (showLicenses = false)} restoreFocus={!showSettings} />
{/if}

{#if closeConfirm}
  {@const closing = tabs.find((t) => t.id === closeConfirm?.id)}
  {#if closing}
    <CloseTabConfirm title={tabNameOverride(closing.userTitle, closing.autoTitle) ?? closing.title} target={closing.target} unsaved={closeConfirm.unsaved ?? false} onConfirm={confirmCloseTab} onCancel={cancelCloseTab} />
  {/if}
{/if}
