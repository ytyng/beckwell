<script lang="ts">
  import { agentState, isWaitingForInput, type AgentState } from '$lib/chat/waiting';
  import { shouldFollowBottom, type ScrollMetrics } from '$ai-chat/scroll.ts';
  import { chatSummaryText } from '$lib/tab-summary';
  import { onMount, onDestroy, tick, untrack } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import { listen, type UnlistenFn } from '@tauri-apps/api/event';
  import { AGENT_LABELS, LOCAL_TARGET, type TargetInfo } from '$lib/tab-spec';
  import { attachmentNote, movedSessionMessage, transferNotes, type TransferNote, type TransferResult } from '$lib/chat/transfer';
  import { createProtocol, formatAge, formatElapsed, modelChoices, type ChatAgent } from '$lib/chat';
  import { parsePersistentSessions, type PersistentSummary } from '$lib/chat/persistent';
  import Markdown from '$lib/chat/Markdown.svelte';
  import TerminalIcon from '$lib/TerminalIcon.svelte';
  import ChatActionIcon from '$lib/chat/ChatActionIcon.svelte';
  import { addInputTab, initialInputTabs, inputTabsDraft, MAX_INPUT_TABS, switchInputTab, type InputTabs } from '$lib/chat/input-tabs';
  import QuestionCard from '$lib/chat/QuestionCard.svelte';
  import MessageQueue from '$lib/chat/MessageQueue.svelte';
  import BackgroundTasks from '$lib/chat/BackgroundTasks.svelte';
  import SessionPicker from '$lib/chat/SessionPicker.svelte';
  import type { SavedSessionSummaries } from '$lib/chat/session-summaries';
  import ChatMenu from '$lib/chat/ChatMenu.svelte';
  import { canDispatch, createQueued, mergeUp, takeNext, type QueuedMessage } from '$lib/chat/queue';
  import { isExternalLink, LINK_ATTRIBUTE } from '$ai-chat/markdown.ts';
  import { COPY_BUTTON_CLASS, handleCopyClick } from '$ai-chat/copy.ts';
  import CopyMarkdownButton from '$lib/chat/CopyMarkdownButton.svelte';
  import { clearHighlights, findMatches, paintHighlights, revealRange } from '$lib/chat/find';
  import { openUrl } from '@tauri-apps/plugin-opener';
  import { commandCompletions, isCommandPrefix, isResumeCommand, matchesCommand, withAppCommands } from '$lib/chat/slash-commands';
  import { attachmentMarker, extensionForMime, imageFiles, isImagePath, quotePath } from '$lib/chat/attachments';
  import type { BackgroundTask, ChatHost, ChatProtocol, Item, ModelChoice, NoteLevel, PermissionDecision, PermissionItem, QuestionItem, RemoteControlState, SessionInfo, SessionSummary, SlashCommand } from '$ai-chat/types.ts';

  type Props = {
    // フォーカス中の区画のタブ (キー・検索・Esc・入力欄へのフォーカスを受ける)
    active: boolean;
    // 見えているか (区画に分けている時は、前面でないタブも見える)。省略時は active
    visible?: boolean;
    // 区画の位置と大きさ (left / top / width / height の CSS)。省略時はタブの領域いっぱい
    rect?: string;
    // 接続先の名前 (config.yaml の targets、またはローカル)
    target: string;
    // このタブで起動するエージェント
    agent: ChatAgent;
    // 入力欄に最初から入れておく文字
    presetMessage?: string;
    // 最初に起動した後、エージェントの準備ができ次第送る文字 (コマンドラインの --submit)。入力欄には入れない
    initialSubmit?: string;
    initialCwd?: string;
    // 最初に起動する時に続きから始めるセッションの ID (別の接続先から移してきたセッション、開き直したタブ)
    initialResume?: string;
    // 最初に起動する時に繋ぐ永続セッションの ID (開き直したタブ。persistent の時だけ)
    initialAttach?: string;
    // 最初に起動した後、続きの会話を並べ終えてから出す注記
    initialNotes?: TransferNote[];
    // agent_reset が返した世代。agent_start に添え、再読み込み前のページが送った起動要求と区別させる
    generation: number;
    // プロセス ID はページ全体で採番する (タブをまたいで重複させず、再利用もしない)
    allocateProcessId: () => number;
    onTitleChange: (title: string) => void;
    // 接続先のアバター (img の src)。会話の先頭に出す。無ければ出さない
    avatar?: string;
    // エージェントの状態が変わった時に呼ぶ (タブバーのインジケーターと色のため)
    onAgentStateChange?: (state: AgentState) => void;
    // セッションの記録を別の接続先へ移した後に呼ぶ。ページがこのタブを、移した先で続きから始めるタブに入れ替える
    onMoveSession?: (move: { target: string; cwd: string; resume: string; notes: TransferNote[]; message: string; model: string }) => void;
    // 横にターミナルを開いているか。onToggleTerminal は開く (このタブの接続先と cwd で) か閉じる
    terminalOpen?: boolean;
    onToggleTerminal?: (cwd: string | null) => void;
    // 最初に起動する時のモデル (移す前のタブで選んでいたもの)。空なら既定のモデル
    initialModel?: string;
    // 永続セッション (ssh の接続先の Claude だけ)。エージェントを接続先で切り離して動かし、
    // タブを閉じても回線が切れても動かし続ける。繋ぎ直すと、それまでの出力を再生してから続ける
    persistent?: boolean;
    // 会話が増えた時・応答が終わった時に呼ぶ (タブ名と要約の生成を予約する。tab-summary.ts)
    onActivity?: () => void;
    // 開き直すために保存する状態 (snapshot) が変わった時に呼ぶ (tab-state.ts)
    onStateChange?: () => void;
    // 要約バー (タブバーの下の欄) を出しているか / 切り替えられるか (config.yaml の tabSummary が有効か)。
    // ⋮ メニューの項目になる。状態はページが持つ
    summaryBar?: boolean;
    summaryAvailable?: boolean;
    onToggleSummaryBar?: () => void;
    // セッションごとに覚えておいたタブ名と要約。続きから始めるセッションの一覧に出す
    sessionSummaries?: SavedSessionSummaries;
  };
  let { active, visible, rect, target, avatar, agent, presetMessage, initialSubmit, initialCwd, initialResume, initialAttach, initialNotes, initialModel, persistent = false, generation, allocateProcessId, onTitleChange, onAgentStateChange, onMoveSession, terminalOpen = false, onToggleTerminal, onActivity, onStateChange, summaryBar = false, summaryAvailable = false, onToggleSummaryBar, sessionSummaries }: Props = $props();
  const remote = target !== LOCAL_TARGET;
  const agentLabel = AGENT_LABELS[agent];
  // 起動するとエージェントが報告した一覧に置き換わる (Claude)
  let models = $state<ModelChoice[]>(modelChoices(agent));
  // 入力欄で補完するスラッシュコマンド
  let commands: SlashCommand[] = withAppCommands([]);

  let items = $state<Item[]>([]);
  // 最後の応答の相対時刻の表示用。表示は 10 秒より細かく変わらないので、その間隔で進める
  let now = $state(Date.now());
  const clock = setInterval(() => (now = Date.now()), 10_000);
  const lastResultIndex = $derived(items.findLastIndex((item) => item.kind === 'result'));
  // ACE の内容。Send ボタンの活性判定用に change イベントで同期する
  let input = $state('');
  // 入力欄のタブ (CYBERNEURA-DEV-1486、chat/input-tabs.ts)。ACE には前面のタブの文字だけを出し、裏のタブの文字はここに持つ
  let inputTabs = $state<InputTabs>(initialInputTabs());
  let cwdInput = $state(initialCwd ?? '');
  let model = $state(untrack(() => initialModel) ?? '');
  let busy = $state(false);
  // 中止を求めて、ターンの終わりを待っている間
  let stopping = $state(false);
  // Send を押してから、添付の完了を待っている間 (入力欄を閉じる)
  let sending = $state(false);
  // 応答待ちの間に送られた指示。エージェントが受け付けられる状態になるたびに、古いものから 1 つずつ送る
  let queue = $state<QueuedMessage[]>([]);
  // Stop / Restart の後は、列を自動では送らない (止めた直後に次の指示が走り出さないように)。Resume か直接の送信で解く
  let queueHeld = $state(false);
  // 保留にした回数。Queue を押してから添付を待つ間に Stop / Restart があったかを、送る時に見分ける
  let holdSerial = 0;

  function holdQueue() {
    queueHeld = true;
    holdSerial++;
  }
  // 送ったターンの通し番号。中止の途中で await している間にターンが替わっていたら、次のターンを止めない
  let turnSerial = 0;
  let stopTimer: ReturnType<typeof setTimeout> | null = null;
  let running = $state(false);
  // エージェントがメッセージを受け付けられる状態か (Codex はスレッドの開始を待つ)
  let ready = $state(false);
  // 今のプロセスから出力が届いたか (列の自動送信の条件。queue.ts の DispatchState)
  let responded = $state(false);
  // agent_stop / agent_start の往復中。この間の再実行は、止める人のいないプロセスを作るので弾く
  let starting = $state(false);
  // 新しいプロセスの agent_start の応答待ち。出力は応答より先に届くことがあるので、running を待たずに起動中とみなす
  let launching = $state(false);
  let session = $state<SessionInfo | null>(null);
  let usage = $state<string | null>(null);
  // Claude Code の sandbox が有効か。分からない時 (リモートの接続先、Codex) は null で、何も出さない
  let sandbox = $state<boolean | null>(null);
  // sandbox の設定を書いている間。この間にもう一度押されても、設定の書き込みと起動し直しを重ねない
  let sandboxChanging = $state(false);
  // Remote Control (/remote-control) の状態。繋いでいない時は null
  let remoteControl = $state<RemoteControlState | null>(null);
  // Claude Code の権限のモード (plan のバッヂに使う)
  let permissionMode = $state<string | null>(null);
  // バックグラウンドで動いているタスク (Claude)。プロセスごとのものなので、起動し直した時と終わった時に消す
  let backgroundTasks = $state<BackgroundTask[]>([]);
  // 行っている途中のアプリ側のコマンド (/plan など) の数。この間に送った指示は列に積み、済んでから送る
  // (/plan の前に、plan のつもりの指示を前のモードで送らない)
  let commandsRunning = $state(0);
  // sandbox の状態の読み出しの通し番号。切り替えの前に始まった読み出しの結果で、切り替えた値を上書きしない
  let sandboxRead = 0;
  // 続きから始められる過去のセッション。会話が始まるまで、一覧を画面に出す
  let pastSessions = $state<SessionSummary[]>([]);
  // このタブが繋いでいる (繋いでいた) 永続セッションの ID。接続先のディレクトリ名
  let persistentId = $state<string | null>(null);
  // 繋いでいた永続セッションのエージェントが終わった。繋ぎ直す先が無い
  let persistentEnded = $state(false);
  // このタブが新しく起動し、まだ何も送っていない永続セッション。閉じた時に終わらせてよいのはこれだけ
  // (画面の項目では判定しない。繋ぎ直しの途中は、会話のあるセッションでも画面が空になっている)。
  // 切れた後は別のタブが繋いで使っているかもしれないので下ろす。終わらせる時も、接続先で未使用を確かめる (only_unused)
  let persistentFresh = false;
  // 今のプロセスに、永続セッションの中継から再生の終わり (beckwell_live) が届いた。届く前に切れた新しいセッションは、
  // 起動に失敗したものとして扱う (ssh や cd の失敗では、接続先にセッションができていない)
  let persistentReached = false;
  // 接続先で動いている、ほかの永続セッション。会話が始まるまで、繋ぐ先として一覧に出す
  let runningSessions = $state<PersistentSummary[]>([]);
  // 繋いでいる (または繋ぎ直せる) 永続セッションがある。cwd 欄の Enter では起動し直さない
  // (起動し直すと今のセッションを終わらせる。終わらせるのは End と Restart のボタンだけにする)
  const persistentLive = $derived(persistent && persistentId !== null && !persistentEnded);
  // 回線が切れて (または繋ぐのに失敗して)、繋ぎ直せる状態
  const canReconnect = $derived(persistent && !running && !starting && persistentId !== null && !persistentEnded);
  // /resume で、会話の途中でも一覧を出している間
  let sessionPickerOpen = $state(false);
  let sessionPicker = $state<SessionPicker>();
  // 権限確認や質問の返事を待っている間は利用者の番 (`isWaitingForInput`)。エージェントが動いている表示は出さず、
  // ページに知らせてタブバーに印を出してもらう (裏のタブで待たれていても気づけるように)
  const waitingForInput = $derived(isWaitingForInput(items));
  const showActivity = $derived(busy && !waitingForInput);
  const currentAgentState = $derived(agentState({
    // 永続セッションの終わりの知らせから agent_exit までは、running でも返事を届ける先が無い
    alive: (running || launching) && !persistentEnded,
    canReconnect,
    ready,
    responded,
    busy,
    waitingForInput,
  }));
  $effect(() => {
    onAgentStateChange?.(currentAgentState);
  });
  // ストリーミングの差分のたびには呼ばない (項目の数と応答待ちの切り替わりだけを見る)。
  // 送るのは静かになってからなので、応答の終わりで busy が下りた時に最後の状態が送られる
  $effect(() => {
    void items.length;
    void busy;
    untrack(() => onActivity?.());
  });
  const activityText = $derived(stopping ? 'Stopping…' : `${agentLabel} is working…`);
  // 会話が始まったか。注記とアプリの側で行ったコマンド (/status など) だけなら、まだ始まっていない
  const startsConversation = (item: Item) => item.kind !== 'note' && item.kind !== 'command';
  const showPastSessions = $derived(
    pastSessions.length > 0 && (sessionPickerOpen || !items.some(startsConversation)),
  );
  const showRunningSessions = $derived(runningSessions.length > 0 && !items.some(startsConversation));
  let logElement: HTMLDivElement;
  let findInput = $state<HTMLInputElement>();
  let editorElement: HTMLDivElement;
  let editor: any;

  // 現在のプロセスの ID。再起動のたびに採番し直し、古いプロセスの残りイベントを捨てる
  let processId = 0;
  // 現在のプロセスとの通信の解釈。スレッド ID などプロセスごとの状態を持つので、起動のたびに作り直す
  let protocol: ChatProtocol | null = null;
  // タブが閉じられた後に agent_start の応答が届いた時、そのプロセスを止めるための印
  let destroyed = false;
  // agent_start の応答より先に agent_exit が届いた時に、running を true に戻さないための記録
  let exitedId = 0;
  // 現在のプロセスを過去のセッションの続きとして起動した時の、そのセッションの ID
  // Move のボタンの表示に使うので $state
  let processResume = $state<string | null>(null);
  // 現在のプロセスを起動した時の cwd 欄の値。過去のセッションの一覧は、このディレクトリのもの
  let processCwd = '';
  // エージェントが報告した作業ディレクトリ (リモートで指定無しに起動した時は、processCwd が空でこちらだけ分かる)
  let reportedCwd = '';
  let rootElement = $state<HTMLDivElement>();
  // 中止の後にプロセスを起動し直した時、続きの会話を並べ終えてから出す注記
  let restartNote: string | null = null;
  // 別の接続先から移してきたセッションの注記。restartNote と同じく、続きの会話を並べ終えてから出す
  let pendingNotes: TransferNote[] = untrack(() => initialNotes ?? []);
  const unlisteners: UnlistenFn[] = [];

  function push(item: Item) {
    items.push(item);
    scrollToBottom();
  }

  function note(text: string, level: NoteLevel = 'info') {
    push({ kind: 'note', text, level });
  }

  // 過去の会話を並べる時は項目を続けて数百個足すので、画面の更新 1 回につき 1 度だけスクロールする
  let scrollScheduled = false;
  // 会話の末尾を読んでいるか。利用者が上へ動かしたら止め、下端まで戻ったら再開する (scroll.ts)。
  // 項目が増える前の位置で決めたいので、スクロールのたびに記録しておく (足した後に測ると、増えた分だけ末尾から離れて見える)
  let followBottom = true;
  let lastScroll: ScrollMetrics = { scrollTop: 0, scrollHeight: 0, clientHeight: 0 };
  function readScroll(): ScrollMetrics {
    const { scrollTop, scrollHeight, clientHeight } = logElement;
    return { scrollTop, scrollHeight, clientHeight };
  }
  function handleLogScroll() {
    const metrics = readScroll();
    followBottom = shouldFollowBottom(followBottom, lastScroll, metrics);
    lastScroll = metrics;
  }

  // 末尾を読んでいる時だけ末尾へ送る。履歴の途中を読んでいる時は動かさない。
  // 利用者が自分で送った時など、末尾を見せるべき時は force で送る
  async function scrollToBottom(force = false) {
    if (force) followBottom = true;
    // 検索の一致を見ている間は、ストリーミングの描画で末尾へ引き戻さない
    if (scrollScheduled || !followBottom || (findOpen && findCount > 0)) return;
    scrollScheduled = true;
    await tick();
    scrollScheduled = false;
    // 待つ間に利用者が上へ戻っていたら送らない
    if (!followBottom || !logElement) return;
    logElement.scrollTo({ top: logElement.scrollHeight });
    // scroll イベントは画面の更新ごとにまとめて届くので、ここで送った直後に利用者が上へ動かすと、
    // イベントには動かした後の位置だけが入る。送った位置を控えておき、そこからの減りを拾う
    lastScroll = readScroll();
  }

  function setTitle(cwd: string | null) {
    // Windows の手元のパス (C:\...) は \ で区切る
    const separator = cwd && /^[A-Za-z]:[\\/]/.test(cwd) ? /[\\/]+/ : /\/+/;
    const directory = cwd ? cwd.split(separator).filter(Boolean).pop() || cwd : '';
    if (remote) onTitleChange(directory ? `${target}: ${directory}` : target);
    else if (directory) onTitleChange(directory);
  }

  // プロセス id との通信に使う口。再起動後に、前のプロセスの応答が今の画面の状態を書き換えないようにする
  function createHost(id: number): ChatHost {
    const current = () => id === processId;
    let writeQueue: Promise<boolean> = Promise.resolve(true);
    return {
      // 再起動後に、前のプロセスの処理の続き (記録の読み出しの後など) が今の画面の項目を書き換えないよう、空を見せる
      get items() {
        return current() ? items : [];
      },
      push: (item) => current() && push(item),
      note: (text, level) => current() && note(text, level),
      scrollToBottom: () => current() && scrollToBottom(),
      // Tauri の invoke は並行に投げると到着順が保証されないので、前の書き込みが終わってから次を投げる
      // (モデルを切り替えた直後に送ったメッセージが、切り替えより先に届かないようにする)
      write(payload) {
        const written = writeQueue.then(async () => {
          if (!current()) return false;
          try {
            await invoke('agent_write', { id, line: JSON.stringify(payload) });
            return true;
          } catch (e) {
            if (current()) note(String(e), 'error');
            return false;
          }
        });
        writeQueue = written;
        return written;
      },
      setBusy: (value) => current() && (busy = value),
      setReady: (value) => {
        if (!current()) return;
        ready = value;
        if (value && processResume === null) loadPastSessions(id);
        if (value && persistent) loadRunningSessions(id);
        if (value && restartNote) {
          note(restartNote);
          restartNote = null;
        }
        if (value && pendingNotes.length > 0) {
          pendingNotes.forEach((n) => note(n.text, n.level));
          pendingNotes = [];
        }
      },
      setSession: (value) => current() && (session = value),
      setUsage: (value) => current() && (usage = value),
      // リモートで作業ディレクトリの指定が無い時は、ここで初めて実際のディレクトリが分かる
      setWorkingDirectory: (cwd) => {
        if (!current()) return;
        reportedCwd = cwd ?? '';
        setTitle(cwd);
      },
      setCommands: (value) => current() && (commands = withAppCommands([...(protocol?.hostCommands ?? []), ...value])),
      // 一覧に無いモデルを選んでいても、選択はそのままにする (次の起動で --model に渡る)
      setModels: (value) => current() && value.length > 0 && (models = value),
      clear: () => {
        if (!current()) return;
        items = [];
        followBottom = true;
        // 始め直した会話のセッション ID は、次の init イベントまで分からない。
        // それまでに起動し直す時 (sandbox の切り替え) に、消した会話の続きにしない
        session = null;
        processResume = null;
      },
      restart: (text) => current() && restartAfterInterrupt(text),
      interruptFailed: (text) => {
        if (!current()) return;
        note(text, 'error');
        endStopping();
      },
      setRemoteControl: (value) => {
        if (!current()) return;
        remoteControl = value;
        // Remote Control で他の端末から続けるつもりの永続セッションを、タブを閉じた時に未使用として終わらせない
        // (claude.ai から送られたメッセージは in.jsonl に残らないので、接続先の未使用の判定では分からない)
        if (value) persistentFresh = false;
      },
      setPermissionMode: (value) => current() && (permissionMode = value),
      setBackgroundTasks: (value) => current() && (backgroundTasks = value),
      // リモートの接続先の設定ファイルは書けない (/sandbox は表示だけにする)
      ...(remote
        ? {}
        : {
            setSandbox: async (enabled: boolean) => {
              if (current()) await changeSandbox(enabled);
            },
          }),
    };
  }

  async function loadPastSessions(id: number) {
    try {
      const list = (await protocol?.listSessions()) ?? [];
      if (id === processId) pastSessions = list;
    } catch (e) {
      if (id === processId) note(`Could not list the past sessions: ${e}`);
    }
  }

  async function loadRunningSessions(id: number) {
    try {
      const list = parsePersistentSessions(await invoke<string>('persistent_sessions', { target }));
      if (id === processId) runningSessions = list.filter((s) => s.id !== persistentId);
    } catch (e) {
      if (id === processId) note(`Could not list the persistent sessions: ${e}`, 'error');
    }
  }

  // 永続セッションのエージェントを接続先で終わらせる (Claude Code のセッションの記録は残るので、後から続きを始められる)。
  // onlyUnused は、誰も使っていない時だけ終わらせる (使われていれば kept)。
  // 終わらせられなかった時は null (接続先に残っているかもしれないので、呼び出し元は ID を捨てない)
  async function stopPersistent(id: string, onlyUnused = false): Promise<'stopped' | 'kept' | null> {
    try {
      return (await invoke<boolean>('persistent_session_stop', { target, id, onlyUnused })) ? 'stopped' : 'kept';
    } catch (e) {
      note(`Could not end the persistent session ${id.slice(0, 8)}. It may still be running on ${target}: ${e}`, 'error');
      return null;
    }
  }

  // resume は続きから始めるセッションの ID。無ければ新しいセッション。
  // attach は繋ぐ永続セッションの ID (永続セッションのタブだけ)。
  // 今の永続セッションと違うものに替える時、今のものは誰も使っていなければ終わらせ、使われていれば接続先に残す
  // (一覧から繋ぎ直せる)。end (Restart のボタン) の時だけ、このタブが繋いでいるものを使われていても終わらせる。
  // 切れた後は別のタブが引き継いで使っているかもしれないので、end でも使われていれば残す
  async function startSession(resume: string | null = null, attach: string | null = null, end = false) {
    if (starting || moving) return;
    starting = true;
    // 起動し直した後に、溜まっていた指示を黙って送り始めない
    holdQueue();
    try {
      const wasConnected = running;
      if (running) {
        await invoke('agent_stop', { id: processId });
        running = false;
      }
      if (destroyed) return;
      const nextPersistentId = persistent ? (attach ?? crypto.randomUUID()) : null;
      // 同じ永続セッションへの繋ぎ直し。タスクは接続先で動き続けているので、再生で置き換わるまで最後の一覧を残す
      // (繋げずに終わっても消さない。一覧が空でなければ記録にタスクのイベントがあり、再生で必ず送り直される)
      const sameSession = attach !== null && attach === persistentId && !persistentEnded;
      if (persistentId && persistentId !== nextPersistentId && !persistentEnded) {
        const previous = persistentId;
        // Remote Control を繋いだものは、他の端末で使っているかもしれないので残す (End と一覧の ✕ では終わらせる)
        const result = remoteControl && !(end && wasConnected) ? 'kept' : await stopPersistent(previous, !(end && wasConnected));
        // 終わらせられなかった時は、新しく始めない (今のセッションに Reconnect / End で戻れるように残す)
        if (result === null || destroyed) return;
        // 画面はこの後で空にするので、起動し終えてから出す
        if (result === 'kept') {
          pendingNotes.push({ text: `the persistent session ${previous.slice(0, 8)} keeps running on ${target}. Connect to it again or end it from the session list`, level: 'info' });
        }
      }
      persistentId = nextPersistentId;
      persistentEnded = false;
      persistentFresh = nextPersistentId !== null && attach === null;
      persistentReached = false;
      runningSessions = [];
      processId = allocateProcessId();
      const id = processId;
      launching = true;
      items = [];
      followBottom = true;
      session = null;
      busy = false;
      ready = false;
      responded = false;
      pastSessions = [];
      sessionPickerOpen = false;
      // 前のプロセスが報告したコマンド (作業ディレクトリごとのスキルを含む) を、新しいプロセスの報告が届くまで残さない
      commands = withAppCommands([]);
      remoteControl = null;
      permissionMode = null;
      if (!sameSession) backgroundTasks = [];
      // 前のプロセスのコマンドは、終わっても数えない (dispatch が processId で見分ける)
      commandsRunning = 0;
      processResume = resume;
      // 前のプロセスが報告した作業ディレクトリを、サブターミナルの cwd に使わせない
      reportedCwd = '';
      const cwd = cwdInput || null;
      // 起動の応答より先に出力が届くことがあるので、先に作っておく
      protocol = createProtocol(agent, createHost(id), {
        resume,
        // エージェントの起動と同じ cwd を渡し、同じディレクトリの記録を読ませる
        readClaudeSessions: (sessionId) => invoke<string>('claude_sessions', { target, cwd, sessionId }),
        persistent,
        model: model || null,
      });
      commands = withAppCommands(protocol.hostCommands ?? []);
      const startedProtocol = protocol;

      const started = await invoke<{ cwd: string | null }>('agent_start', {
        id,
        generation,
        target,
        agent,
        cwd,
        model: model || null,
        resume,
        persistent: nextPersistentId ? { id: nextPersistentId, attach: attach !== null } : null,
      });
      if (destroyed) {
        await invoke('agent_stop', { id });
        // まだ何も送っていない新しい永続セッションは、繋ぐ人がいなくなるので終わらせる
        if (nextPersistentId && attach === null) void stopPersistent(nextPersistentId, true);
        return;
      }
      // リモートで作業ディレクトリの指定が無い時は null。cwd 欄は空のままにして、Restart でも指定無しで起動させる。
      // 永続セッションに繋いだ時も null (起動した時のディレクトリへは移らない)。cwd 欄は、繋ぐ前に入れたセッションのものを残す
      cwdInput = started.cwd ?? (attach !== null ? cwdInput : '');
      // 作業ディレクトリが変わったら、sandbox の表示を消して読み直しを待つ。前のディレクトリの状態のまま
      // Sandbox のボタンを出していると、押した時に新しいディレクトリの側の設定を書き換える
      if (processCwd !== cwdInput) sandbox = null;
      processCwd = cwdInput;
      setTitle(started.cwd);
      const where = started.cwd ? ` in ${started.cwd}` : '';
      // リモートでは、この時点で起動できているのは手元の ssh / kubectl まで (接続の失敗はこの後に届く)
      if (attach) note(`connecting to the persistent session ${attach.slice(0, 8)} on ${target}`);
      else note(remote ? `connecting to ${target}: ${agent}${where}${persistent ? ' (persistent)' : ''}` : `${agent} started${where}`);
      if (exitedId !== id) {
        running = true;
        startedProtocol.start({ cwd: started.cwd });
        if (active) editor?.focus();
      }
    } catch (e) {
      note(String(e), 'error');
    } finally {
      starting = false;
      launching = false;
    }
  }

  // 回線が切れた永続セッションに繋ぎ直す。画面はそれまでの出力の再生で作り直す
  function reconnect() {
    if (!canReconnect || !persistentId) return;
    startSession(null, persistentId);
  }

  // Restart や過去のセッションの続きが、そのセッションのディレクトリで起動するように cwd 欄を合わせてから繋ぐ
  function attachSession(other: PersistentSummary) {
    if (starting) return;
    cwdInput = other.cwd;
    startSession(null, other.id);
  }

  async function endRunningSession(id: string) {
    const before = runningSessions;
    runningSessions = runningSessions.filter((s) => s.id !== id);
    if ((await stopPersistent(id)) === null) runningSessions = before;
  }

  // このタブの永続セッションを終わらせる。タブは止まった状態で残る (Start で新しく始められる)
  async function endPersistent() {
    if (!persistentId || starting) return;
    const id = persistentId;
    starting = true;
    try {
      if (running) {
        await invoke('agent_stop', { id: processId });
        running = false;
        ready = false;
        busy = false;
      }
      if ((await stopPersistent(id)) !== null) {
        persistentId = null;
        // agent_stop で止めたプロセスには agent_exit が届かないので、ここで消す
        backgroundTasks = [];
        note(`ended the persistent session ${id.slice(0, 8)}`);
      }
    } finally {
      starting = false;
    }
  }

  // 中止しても止まらなかったコマンドを、プロセスごと終わらせる。同じセッションの続きとして起動し直す
  async function restartAfterInterrupt(text: string) {
    if (starting) return;
    restartNote = text;
    cwdInput = processCwd;
    await startSession(session?.sessionId || processResume);
  }

  // セッションを別の接続先 (または別のディレクトリ) へ移す画面。Claude だけ (記録を Claude Code の形式で読み書きする)
  let moveOpen = $state(false);
  let moveTargets = $state<TargetInfo[]>([]);
  let moveTarget = $state('');
  let moveCwd = $state('');
  let moving = $state(false);
  let moveError = $state('');
  // 移せるセッション。まだ何も送っていない続きのセッションは、init イベントが届かず session が空のまま
  // 永続セッションは移さない (記録を写しても、接続先で動いているエージェントは元の場所に残る)
  const movableSessionId = $derived(agent === 'claude' && !persistent ? session?.sessionId || processResume : null);

  async function openMove() {
    moveOpen = true;
    moveError = '';
    try {
      const list = await invoke<{ targets: TargetInfo[]; error: string | null }>('get_targets');
      moveTargets = list.targets.filter((t) => t.agents.includes('claude'));
      if (list.error) moveError = list.error;
    } catch (e) {
      moveTargets = [];
      moveError = String(e);
    }
    if (!moveTargets.some((t) => t.name === moveTarget)) {
      moveTarget = moveTargets.find((t) => t.name !== target)?.name ?? moveTargets[0]?.name ?? '';
    }
  }

  // 記録を移した先へ書いてから、ページにタブを入れ替えてもらう (このタブのプロセスは入れ替えで止まる)。
  // 移す元の記録は消さないので、失敗してもこのタブはそのまま使える
  async function moveSession() {
    const sessionId = movableSessionId;
    // 添付を待って送ろうとしている間 (sending) も移さない。待ち終えた送信が、写した後の元のプロセスに届いてしまう
    // 貼り付け / ドロップした画像を取り込んでいる間 (pendingBatches) も移さない。取り込み終えた印が、写した後の消えるタブに入ってしまう
    // sandbox を切り替えている間 (sandboxChanging) も移さない。切り替えの起動し直しが、移している間は行われずに終わる
    if (!sessionId || !moveTarget || moving || busy || starting || sending || pendingBatches > 0 || sandboxChanging) return;
    moving = true;
    moveError = '';
    const from = { target, cwd: processCwd };
    const to = { target: moveTarget, cwd: moveCwd.trim() };
    try {
      await modelChange;
      const result = await invoke<TransferResult>('claude_session_transfer', {
        sessionId,
        fromTarget: target,
        fromCwd: processCwd || null,
        toTarget: to.target,
        toCwd: to.cwd || null,
      });
      if (destroyed) return;
      // 書きかけの下書き (裏の入力欄のタブも含む) と、まだ送っていない列の指示は、移した先の入力欄の下に残す
      // (タブの入れ替えで消えないように)
      const leftovers = [editor ? inputTabsDraft(inputTabs, editor.getValue()) : '', ...queue.map((q) => q.text)].map((t) => t.trim()).filter(Boolean);
      const message = [movedSessionMessage(from, to), ...leftovers].join('\n\n');
      const notes = transferNotes(sessionId, from, to, result);
      const attachments = attachmentNote(leftovers, from, to, LOCAL_TARGET);
      if (attachments) notes.push(attachments);
      moveOpen = false;
      onMoveSession?.({ target: to.target, cwd: to.cwd, resume: sessionId, notes, message, model });
    } catch (e) {
      moveError = String(e);
    } finally {
      moving = false;
    }
  }

  // 応答の途中のターンを中止する。プロセスは止めず、続けてメッセージを送れる状態に戻す
  async function interrupt() {
    if (!busy || stopping || !protocol) return;
    stopping = true;
    // 止めるのは次の指示を差し込むためなので、溜まっていた指示をターンの終わりで送り始めない
    holdQueue();
    const id = processId;
    const turn = turnSerial;
    const current = protocol;
    const sameTurn = () => id === processId && current === protocol && turn === turnSerial && busy;
    // 返事を待っている権限確認は断っておく (エージェントが応答を待ったまま、中止を処理しないことがないように)
    // 対象は押した時点のものに固定し、1 つ断るたびにターンが替わっていないかを見る
    // (await の間に次のターンが始まると、そのターンの権限確認まで断ってしまう)
    const pending = items.filter((item): item is PermissionItem | QuestionItem => (item.kind === 'permission' || item.kind === 'question') && !item.decision);
    for (const item of pending) {
      if (!sameTurn()) return;
      if (item.kind === 'permission') await respondPermission(item, 'deny');
      else await answerQuestion(item, null);
    }
    if (!sameTurn()) return;
    if (!(await current.interrupt())) {
      if (sameTurn()) {
        endStopping();
        note('Could not stop the response', 'error');
      }
      return;
    }
    // ターンの終わりが届かない時に、押し直せるように戻す
    if (stopTimer) clearTimeout(stopTimer);
    stopTimer = setTimeout(() => {
      stopTimer = null;
      if (!sameTurn() || !stopping) return;
      stopping = false;
      note('The agent has not stopped yet. Press Stop again, or Restart to end the process.', 'error');
    }, INTERRUPT_TIMEOUT_MS);
  }

  // 中止待ちを解き、Stop を押し直せる状態に戻す
  function endStopping() {
    stopping = false;
    if (stopTimer) {
      clearTimeout(stopTimer);
      stopTimer = null;
    }
  }

  $effect(() => {
    // ターンが終わったら (中止できても、その前に終わっても) 中止待ちを解く
    if (!busy) endStopping();
  });

  // sandbox の設定は Claude Code の外 (ターミナルの /sandbox など) からも変わるので、節目ごとに読み直す
  async function refreshSandbox() {
    if (agent !== 'claude' || remote) return;
    const id = processId;
    const read = ++sandboxRead;
    try {
      const enabled = await invoke<boolean | null>('claude_sandbox_status', { target, cwd: processCwd || null });
      if (id === processId && read === sandboxRead) sandbox = enabled;
    } catch (e) {
      console.error('Failed to read the sandbox setting:', e);
    }
  }

  // sandbox を有効 / 無効にする (ヘッダーの Sandbox と /sandbox on / off)。起動済みの claude が設定の変更を拾うとは限らないので、
  // 同じセッションの続きとして起動し直す (まだ会話が無ければ、新しいセッションとして起動し直す)
  async function changeSandbox(enabled: boolean) {
    // 断った時は列を保留にする (sandbox を切り替えたつもりで溜めた指示を、切り替えずに送らない)
    const refuse = (text: string) => {
      note(text, 'error');
      holdQueue();
    };
    if (remote) return refuse('The sandbox setting can only be changed on the local target');
    // /sandbox on / off は応答の途中でも送れる。起動し直すと実行中のターンが止まるので断る
    if (starting || busy || sandboxChanging || moving) return refuse('Wait until the response finishes to change the sandbox');
    // 起動し直すと Remote Control も切れる。別の端末から始めたターンは busy にならないので、ここで止めてしまうこともある
    if (remoteControl) return refuse('Disconnect Remote Control (/remote-control off) before changing the sandbox');
    sandboxChanging = true;
    try {
      // 表示中の値は、外のツールが書き換えた後も古いままのことがあるので、読み直してから「既にそう」と判断する
      const current = await invoke<boolean | null>('claude_sandbox_status', { target, cwd: processCwd || null });
      if (current === enabled) {
        sandboxRead++;
        sandbox = current;
        note(`The sandbox is already ${enabled ? 'enabled' : 'disabled'}`);
        return;
      }
      await invoke('claude_sandbox_set', { target, cwd: processCwd || null, enabled });
      // 起動し直した後の読み直しを待たずに反映する (その間の /sandbox on / off を、古い値で「既にそう」と断らない)
      sandboxRead++;
      sandbox = enabled;
      cwdInput = processCwd;
      await startSession(session?.sessionId || processResume);
      // startSession が起動し直さずに戻った時 (起動の途中など) も、切り替える前のプロセスへ溜めた指示を送らない
      holdQueue();
    } catch (e) {
      // 書けなかった時も、切り替えたつもりで溜めた指示を送らない
      refuse(String(e));
    } finally {
      sandboxChanging = false;
    }
  }

  $effect(() => {
    // 前面に出た時と、応答が終わった時に読み直す
    if (active && !busy && running) refreshSandbox();
  });

  // 一覧を引いた後に cwd 欄が書き換えられていても、一覧を引いたディレクトリで続きを始める
  // (別のディレクトリでは、選んだセッションの記録が見つからない)
  function resumeSession(sessionId: string) {
    if (starting) return;
    cwdInput = processCwd;
    startSession(sessionId);
  }

  // /resume の一覧を待っている要求の番号。待つ間に別のメッセージを送ったら進めて、古い要求を無効にする
  let sessionPickerRequest = 0;

  // /resume: 過去のセッションの一覧を、会話の途中でも出す。
  // focusFilter は、入力欄から直接送った時。すぐ絞り込めるよう、絞り込みの欄にフォーカスを移す
  // (列から送られた時は移さない。利用者が次の指示を打っている途中かもしれない)
  async function openSessionPicker(focusFilter: boolean) {
    const id = processId;
    const request = ++sessionPickerRequest;
    await loadPastSessions(id);
    // 一覧を待つ間に起動し直したか、別のメッセージを送っていたら、後から一覧を開かない
    if (id !== processId || request !== sessionPickerRequest) return;
    if (pastSessions.length === 0) {
      note('No previous sessions in this directory');
      return;
    }
    sessionPickerOpen = true;
    scrollToBottom(true);
    // 一覧を待つ間に次の指示を打ち始めていたら、その入力を奪わない
    if (!focusFilter || input.trim()) return;
    await tick();
    if (!active || id !== processId || request !== sessionPickerRequest) return;
    // 一覧を待つ間に Settings やサブターミナルへ移っていたら、そこからフォーカスを奪わない
    // (このタブは前面のままなので、active では分からない)
    const focusedElement = document.activeElement;
    if (focusedElement && focusedElement !== document.body && !rootElement?.contains(focusedElement)) return;
    sessionPicker?.focusFilter();
  }

  // ⋮ メニューでモデルを選んだ時。起動中に切り替えられるエージェントでは、その場で切り替える
  // (切り替えられないエージェントと起動前は、次の起動で使う)。
  // ready を待たない。書き込みは直列なので、過去の会話を並べている間に変えても、次のメッセージより先に届く
  // 送っている途中のモデルの切り替えの要求。Move は書き込みを待ってから記録を写す。
  // 結果が記録に入るのを待てるとは限らないので、選んだモデルは移した先のタブにも渡し、--model で起動させる
  let modelChange: Promise<void> = Promise.resolve();

  function changeModel(value: string) {
    // 記録を移している間に切り替えると、その結果が写した記録に入らない (メニューの項目も押せない)
    if (moving) return;
    model = value;
    if (running) modelChange = protocol?.setModel?.(model).catch(() => {}) ?? Promise.resolve();
  }

  async function send() {
    // 記録を移している間は会話を進めない (写した記録に入らないまま、移した先のタブに入れ替わってしまう)
    if (moving) return;
    // 押した時点の状態。添付を待つ間に応答が終わったり Stop されたりしても、押した時の意図 (応答中なら列に積む、
    // Stop の前に書いた指示なら保留のまま) で扱う
    const pressedBusy = busy;
    const pressedHold = holdSerial;
    // 押した時にコマンド (/plan など) や sandbox の切り替えを行っていたら、添付を待つ間にそれが済んでも列に積む
    // (失敗していれば保留のまま)
    const pressedCommand = commandsRunning > 0 || sandboxChanging;
    // 添付の途中なら、印が入ってから送る (画像なしで送った後に印だけ残らないように)。
    // 待っている間に次の添付が来ることがあるので、無くなるまで待つ。その間は入力欄を閉じ、打った文字が今の送信に混ざらないようにする
    if (pendingBatches > 0) {
      sending = true;
      try {
        while (pendingBatches > 0) await attachmentQueue;
      } finally {
        sending = false;
      }
    }
    const text = (editor?.getValue() ?? '').trim();
    // 起動し直している間 (中止の後の Codex の再起動など) は、終わらせるプロセスに書き込んでしまうので送らない
    if (!text || !running || !ready || starting || !protocol) return;
    // コマンド名を打ち切って送ると、補完の候補が開いたまま残り、入力欄を空にした時に全ての候補で開き直る
    editor.completer?.detach();
    editor.setValue('', -1);
    // アプリの側で行うコマンド (/remote-control など) は、エージェントの応答を待たないので列に積まずにすぐ行う
    if (matchesCommand(text, protocol.hostCommands ?? [])) {
      await dispatch(text, true);
      return;
    }
    // 応答待ちの間は列に積む。添付を待つ間に応答が終わっていても、送られる前の列があればその後ろに積む
    // (直接送ると、先に積んだ指示を追い越す)。保留中の列は、直接の送信が再開の合図なので追い越してよい
    // sandbox の設定を書いている間に送ると、書き終えた後の起動し直しでそのターンが止まるので、列に積む
    if (pressedBusy || pressedCommand || busy || sandboxChanging || commandsRunning > 0 || (queue.length > 0 && !queueHeld)) {
      // 空の列に積む時は、前の Stop / Restart の保留を引きずらない
      // (保留は Stop の時点で溜まっていた指示のためのもの。Stop してから打った指示は、止まり次第送ってよい)。
      // 押した後に Stop された指示は、Stop の前に書いたものなので保留のままにする
      if (queue.length === 0 && pressedHold === holdSerial) queueHeld = false;
      queue.push(createQueued(text));
      return;
    }
    // 自分で送った以上、次の指示に進んでよい
    queueHeld = false;
    await dispatch(text, true);
  }

  // 利用者のメッセージを送る (入力欄から直接、または列の先頭)。typed は入力欄から直接送った時
  async function dispatch(text: string, typed = false) {
    if (!protocol) return;
    if (isResumeCommand(text)) {
      // 一覧を出している間は busy にならないので、列の続きを送らない (送ると sessionPickerRequest が進んで一覧が消える)。
      // 選べば startSession が保留を続け、選ばずに進めるなら Resume か直接の送信で解く
      holdQueue();
      await openSessionPicker(typed);
      return;
    }
    // コマンドと結果はプロトコルが command の項目として並べる (user の項目にすると、応答の途中のターンを区切ってしまう)
    if (protocol.runCommand && matchesCommand(text, protocol.hostCommands ?? [])) {
      followBottom = true;
      const id = processId;
      commandsRunning++;
      try {
        const result = await protocol.runCommand(text);
        // 失敗したら、待つ間に溜めた指示を自動では送らない (Resume で送る)
        if (result && !result.ok && id === processId) holdQueue();
      } finally {
        if (id === processId) commandsRunning--;
      }
      return;
    }
    sessionPickerOpen = false;
    sessionPickerRequest++;
    turnSerial++;
    busy = true;
    persistentFresh = false;
    // 自分で送ったメッセージと、その応答は見えるようにする
    followBottom = true;
    push({ kind: 'user', text });
    await protocol.send(text);
  }

  // エージェントが受け付けられる状態になったら、列の先頭を送る。送ると busy になるので、次は応答が終わってから
  $effect(() => {
    if (moving || sandboxChanging || commandsRunning > 0 || !canDispatch({ queued: queue.length, held: queueHeld, busy, ready, responded, running, starting })) return;
    const text = takeNext(queue);
    if (text) untrack(() => dispatch(text));
  });

  function editQueued(index: number, text: string) {
    if (queue[index]) queue[index].text = text;
  }

  function mergeQueued(index: number) {
    mergeUp(queue, index);
  }

  function removeQueued(index: number) {
    queue.splice(index, 1);
  }

  function resumeQueue() {
    queueHeld = false;
  }

  async function respondPermission(item: PermissionItem, decision: PermissionDecision) {
    if (item.decision || !protocol) return;
    item.decision = decision;
    await protocol.respondPermission(item, decision);
  }

  // 質問に答える。answers が null なら答えずに断る
  async function answerQuestion(item: QuestionItem, answers: Record<string, string> | null) {
    if (item.decision || !protocol?.answerQuestion) return;
    item.decision = answers ? 'answered' : 'declined';
    item.answers = answers ?? {};
    await protocol.answerQuestion(item, answers);
  }

  // 中止を求めてから、ターンの終わりが届くまで待つ時間
  const INTERRUPT_TIMEOUT_MS = 10_000;

  // 端末の色付けなどのエスケープシーケンス (Codex のログに含まれる)
  const ANSI_ESCAPE = /\u001b\[[0-9;?]*[ -/]*[@-~]/g;

  async function setupEditor() {
    const ace = await import('ace-builds');
    await import('ace-builds/src-noconflict/mode-markdown');
    await import('ace-builds/src-noconflict/theme-monokai');
    await import('ace-builds/src-noconflict/keybinding-vscode');
    await import('ace-builds/src-noconflict/ext-language_tools');

    // import を待つ間にタブが閉じられていたら、破棄する人のいないエディタを作らない
    if (destroyed) return;
    editor = ace.edit(editorElement);
    editor.setReadOnly(!running);
    editor.setTheme('ace/theme/monokai');
    editor.session.setMode('ace/mode/markdown');
    editor.setKeyboardHandler('ace/keyboard/vscode');
    editor.session.setUseWrapMode(true);
    // 行頭で / を打つと、スラッシュコマンドの候補を出す。補完はこれだけにする (Markdown の単語の補完は出さない)
    const slashCompleter = {
      // 既定では / : - が単語の区切りになり、候補の絞り込みに使う文字 (打ちかけのコマンド名) が途中で切れる
      identifierRegexps: [/[\w\/:.-]/],
      getCompletions(_editor: any, session: any, position: { row: number; column: number }, _prefix: string, callback: (error: null, completions: unknown[]) => void) {
        const before = session.getLine(position.row).slice(0, position.column);
        callback(null, isCommandPrefix(position.row, before) ? commandCompletions(commands) : []);
      },
    };
    editor.setOptions({
      fontSize: '14px',
      showPrintMargin: false,
      enableBasicAutocompletion: [slashCompleter],
      enableLiveAutocompletion: [slashCompleter],
    });
    // 右下に重ねる入力欄のタブ (CYBERNEURA-DEV-1486) の高さぶん、末尾の後ろに余白を足す。
    // 末尾までスクロールした時と、文字が入力欄に収まる時は、最後の行がタブの列に隠れない
    editor.renderer.setScrollMargin(0, 20, 0, 0);
    editor.session.on('change', () => {
      input = editor.getValue();
    });
    if (presetMessage) editor.setValue(presetMessage, 1);

    editor.commands.addCommand({
      name: 'sendInput',
      bindKey: { win: 'Ctrl-Enter', mac: 'Command-Enter' },
      exec: send,
    });
    editorElement.addEventListener('paste', handlePaste, true);
    // ACE のコマンドに届かないことがあるので、DOM 側でも拾う (メインページと同じ)
    editorElement.addEventListener(
      'keydown',
      (event) => {
        if (event.key === 'Enter' && (event.metaKey || event.ctrlKey) && !event.shiftKey && !event.altKey) {
          event.preventDefault();
          event.stopPropagation();
          send();
        } else if (
          event.key === 'Escape' &&
          busy &&
          !findOpen &&
          !editor?.completer?.activated &&
          // IME の変換を取り消す Esc で、応答まで止めない
          !event.isComposing &&
          event.keyCode !== 229
        ) {
          // 補完の候補が開いている時の Esc は、候補を閉じるのに使う。
          // 検索バーが開いている時は、handleWindowEscape が検索を閉じる
          event.preventDefault();
          event.stopPropagation();
          interrupt();
        }
      },
      true,
    );
  }

  $effect(() => {
    // editor は $state ではないので、running を先に読んで依存に登録する
    // (editor?.setReadOnly(!running) だと、editor が無い間は running が読まれず、以後再実行されない)
    const readOnly = !running || sending || moving;
    editor?.setReadOnly(readOnly);
  });

  // 区画に分けている時は、Tab キーでこのタブの中 (cwd 欄など) へ入って前面になることがある。その時は中のフォーカスを動かさない
  $effect(() => {
    if (active && !rootElement?.contains(document.activeElement)) editor?.focus();
  });

  // 権限確認に答えると、作業中の表示が会話の末尾に戻ってくる。会話が長いと画面外に出るので、見える位置まで送る
  $effect(() => {
    if (showActivity) scrollToBottom();
  });

  // 添付は 1 つずつ順に行う (続けてペースト / ドロップしても順が入れ替わらないように)。send はこれが空くのを待つ
  let attachmentQueue: Promise<void> = Promise.resolve();
  // 入れる場所は、保存を待つ間に文字を打たれてもずれないよう ACE のアンカーで覚える。前の添付がまだ終わっていない間に
  // 次のペースト / ドロップが来たら同じアンカーを使う (別に作ると同じ位置に残り、後の分が前に入る)
  let pendingAnchor: any = null;
  // Move の可否にも使うので $state
  let pendingBatches = $state(0);

  // 1 回のペースト / ドロップの分をまとめて入れる。text は入れる文字 (印、またはそのままのパス) を返す。
  // 1 つ入れるたびにアンカーをその後ろへ進める (アンカーは入れた文字の左に残るので、進めないと順が逆になる)。
  // 失敗したものは注記にして次へ進む
  function insertInOrder(entries: { label: string; text: () => Promise<string> }[]) {
    if (!editor || entries.length === 0) return;
    if (!pendingAnchor) {
      const { row, column } = editor.getCursorPosition();
      pendingAnchor = editor.session.doc.createAnchor(row, column);
    }
    const anchor = pendingAnchor;
    pendingBatches++;
    const batch = async () => {
      for (const { label, text } of entries) {
        try {
          const inserted = await text();
          const position = anchor.getPosition();
          const cursor = editor.getCursorPosition();
          const end = editor.session.insert(position, `${inserted} `);
          anchor.setPosition(end.row, end.column, true);
          // カーソルが挿入位置のままなら、入れた文字の後ろへ進める
          if (cursor.row === position.row && cursor.column === position.column) editor.moveCursorToPosition(end);
        } catch (e) {
          note(`Could not attach ${label}: ${e}`, 'error');
        }
      }
      if (--pendingBatches === 0) {
        anchor.detach();
        pendingAnchor = null;
      }
      // 待つ間に別のタブへ移っていたら、裏にある入力欄にフォーカスを奪わせない
      if (active) editor.focus();
    };
    attachmentQueue = attachmentQueue.then(batch, batch);
  }

  // タブ名と要約に渡す、会話の最近の部分
  export function summaryText(): string {
    return chatSummaryText(items);
  }

  // 応答の途中か (タブ名と要約は応答が終わってから作る)
  export function isBusy(): boolean {
    return busy;
  }

  // 今の会話のセッション ID (タブ名と要約をセッションごとに覚えるため)。続きから起動した直後は、
  // 最初のメッセージまで init が届かないので、続きの元の ID。新しいセッションで何も送っていなければ null
  export function sessionKey(): string | null {
    return session?.sessionId || processResume || null;
  }

  // 次の起動で同じタブを開き直すための状態 (tab-state.ts)。cwd は cwd 欄 (Restart と同じ起動になる)。
  // resume は、記録がディスクにあると分かるセッションだけ: この起動で利用者のメッセージを送っていれば今のセッション、
  // そうでなければ続きから起動した時のセッション (Claude Code は最初のメッセージまで記録を書かないので、
  // 何も送っていないセッションの ID で --resume すると起動に失敗する)。永続セッションは attach で繋ぎ直す
  export function snapshot(): { cwd: string; resume: string | null; attach: string | null; model: string; draft: string } {
    const attach = persistent && persistentId && !persistentEnded ? persistentId : null;
    const resume = attach ? null : (items.some((item) => item.kind === 'user') && session ? session.sessionId : processResume);
    return { cwd: cwdInput, resume, attach, model, draft: draftText() };
  }

  // 入力欄の今の文字。入力欄 (ACE) ができるまでは、開く時に渡された文字を返す (その間に保存が走っても、
  // 開き直した下書きや閉じたタブから戻した下書きを「空」として書かないように)。
  // 入力欄のタブが複数ある時は、文字のあるタブを空行でつないだもの (裏のタブの文字も閉じる前の確認と記録に含める)
  export function draftText(): string {
    return editor ? inputTabsDraft(inputTabs, input) : (presetMessage ?? '');
  }

  // 入力欄のタブを切り替えられるか。添付の印を入れている間 (ACE のアンカーが今の文字を指している) と、
  // 添付を待って送ろうとしている間・記録を移している間は切り替えない
  const inputTabsLocked = $derived(pendingBatches > 0 || sending || moving);

  function showInputTab(next: InputTabs & { text: string }) {
    // 今のタブのまま (前面の番号を押した、上限で + が効かない) なら、文字も取り消しの履歴も触らない
    if (next.active === inputTabs.active && next.slots.length === inputTabs.slots.length) return;
    inputTabs = { slots: next.slots, active: next.active };
    if (!editor) return;
    editor.completer?.detach();
    editor.setValue(next.text, 1);
    // 取り消しで別のタブの文字に戻らないように、履歴は切り替えるたびに捨てる
    editor.session.getUndoManager().reset();
    editor.focus();
  }

  function selectInputTab(index: number) {
    if (!editor || inputTabsLocked) return;
    showInputTab(switchInputTab(inputTabs, editor.getValue(), index));
  }

  function newInputTab() {
    if (!editor || inputTabsLocked) return;
    showInputTab(addInputTab(inputTabs, editor.getValue()));
  }

  // タブを閉じる前の確認 (CloseTabConfirm) を取り消した後に、フォーカスを入力欄へ戻す
  export function focusInput() {
    editor?.focus();
  }

  /** node がこのタブの中身か (区画に分けている時、フォーカスを受けた要素がどの区画のものかを決める) */
  export function containsNode(node: Node): boolean {
    return rootElement?.contains(node) ?? false;
  }

  // snapshot に入るものが変わったら、ページに保存を予約させる
  $effect(() => {
    void [input, inputTabs, cwdInput, model, session, processResume, persistentId, persistentEnded, items.length];
    untrack(() => onStateChange?.());
  });

  // ウィンドウにドロップされたファイル。ドロップされた順にカーソル位置へ入れる。画像は tmp に複製して印に、
  // それ以外はパスのまま (空白を含めば引用符で囲む)。リモートの接続先は手元の tmp を読めないので、画像もパスのまま
  export function insertPaths(paths: string[]) {
    // 記録を移している間は受け付けない (取り込み終えた印が、移した後に消えるこのタブに入ってしまう)
    if (!editor || moving) return;
    if (remote && paths.some(isImagePath)) note('Images are not attached on remote targets (the path was inserted as is)');
    insertInOrder(
      paths.map((path) => ({
        label: path,
        text: !remote && isImagePath(path) ? async () => attachmentMarker(await invoke<string>('import_attachment', { path })) : async () => quotePath(path),
      })),
    );
  }

  // 貼り付けられた画像。ACE が文字として受け取る前に拾い、tmp に置いて印を入れる
  function handlePaste(event: ClipboardEvent) {
    const files = imageFiles(event.clipboardData);
    if (files.length === 0) return;
    event.preventDefault();
    event.stopPropagation();
    // insertPaths と同じく、記録を移している間は受け付けない
    if (moving) return;
    if (remote) {
      note('Images cannot be pasted on remote targets');
      return;
    }
    const entries = [];
    for (const file of files) {
      const extension = extensionForMime(file.type);
      if (!extension) {
        note(`Unsupported image type: ${file.type}`, 'error');
        continue;
      }
      entries.push({
        label: 'the pasted image',
        text: async () => {
          const bytes = new Uint8Array(await file.arrayBuffer());
          // 本体は raw body で送る (JSON の base64 を経由しない)。形式はヘッダーで渡す
          return attachmentMarker(await invoke<string>('save_attachment', bytes, { headers: { 'x-extension': extension } }));
        },
      });
    }
    insertInOrder(entries);
  }

  // 会話の中の検索 (Cmd+F)。一致は CSS Custom Highlight API で塗り、DOM には触らない
  // (Markdown の描画やストリーミングが DOM を書き換えても、検索の側でやり直すだけで済む)。
  // ハイライトの登録はページ全体で 1 つなので、前面のタブが自分の一致で上書きする。findOwner はこのタブの印
  const findOwner = {};
  // macOS の Ctrl+F はキャレットの移動なので奪わない
  const isMac = typeof navigator !== 'undefined' && /Mac|iPhone|iPad/.test(navigator.platform);
  let findOpen = $state(false);
  let findQuery = $state('');
  let findCount = $state(0);
  let findTruncated = $state(false);
  // 現在の一致の位置 (0 始まり)。一致が無い時は -1
  let findIndex = $state(-1);
  let findRanges: Range[] = [];
  let findObserver: MutationObserver | null = null;
  let findScheduled = false;

  function paintFind() {
    paintHighlights(findOwner, findRanges, findRanges[findIndex]);
  }

  // reveal: 現在の一致が見える位置までスクロールする。会話の更新に合わせた再検索ではスクロールしない
  // (読んでいる場所が、エージェントの出力に引っ張られないように)
  function runFind(reveal: boolean) {
    if (!logElement) return;
    const result = findMatches(logElement, findQuery);
    findRanges = result.ranges;
    findTruncated = result.truncated;
    findCount = findRanges.length;
    if (findCount === 0) findIndex = -1;
    else if (findIndex < 0 || reveal) findIndex = 0;
    else findIndex = Math.min(findIndex, findCount - 1);
    if (active) paintFind();
    if (reveal && findRanges[findIndex]) revealRange(findRanges[findIndex], logElement);
  }

  // ストリーミング中は DOM が細かく書き換わるので、次のフレームにまとめて探し直す
  function scheduleFind() {
    if (findScheduled) return;
    findScheduled = true;
    requestAnimationFrame(() => {
      findScheduled = false;
      // 閉じたタブで探し直すと、外された会話の DOM を指す Range をまた登録してしまう
      if (findOpen && !destroyed) runFind(false);
    });
  }

  async function openFind() {
    if (!findOpen) {
      findOpen = true;
      findObserver = new MutationObserver(scheduleFind);
      // ツールの項目の開閉 (open 属性) でも、探せる文字が変わる
      findObserver.observe(logElement, { childList: true, subtree: true, characterData: true, attributes: true, attributeFilter: ['open'] });
      if (findQuery) runFind(false);
    }
    await tick();
    findInput?.focus();
    findInput?.select();
  }

  function closeFind() {
    if (!findOpen) return;
    findOpen = false;
    findObserver?.disconnect();
    findObserver = null;
    findRanges = [];
    findCount = 0;
    findIndex = -1;
    clearHighlights(findOwner);
    if (active) editor?.focus();
  }

  function stepFind(delta: number) {
    if (findCount === 0) return;
    findIndex = (findIndex + delta + findCount) % findCount;
    paintFind();
    revealRange(findRanges[findIndex], logElement);
  }

  // Enter / Shift+Enter は検索欄の時だけ。Esc は handleWindowEscape が受ける
  function handleFindKeydown(event: KeyboardEvent) {
    // IME の変換を確定する Enter では進まない
    if (event.isComposing || event.keyCode === 229) return;
    if (event.key === 'Enter' && event.target === findInput) {
      event.preventDefault();
      stepFind(event.shiftKey ? -1 : 1);
    }
  }

  // Esc は window で受ける (会話や入力欄をクリックして検索バーからフォーカスが外れた後でも閉じられるように)。
  // capture ではなく bubble で受けるのは、入力欄の ACE が補完の一覧を閉じるのに使った Esc
  // (ACE が伝播を止める) を横取りしないため。
  // 検索バーが開いていれば検索を閉じるだけにする (応答の中止は取り消せないので、後回しにする)。
  // 閉じていて応答待ちなら、会話の上 (入力欄の外) で押した Esc で中止する。入力欄の Esc は ACE の keydown で拾う
  // 横に開いたターミナルなど、このタブの外で押されたキー
  function isOutside(event: KeyboardEvent) {
    const target = event.target;
    return target instanceof Node && target !== document.body && !rootElement?.contains(target);
  }

  function handleWindowEscape(event: KeyboardEvent) {
    if (!active || event.key !== 'Escape' || event.defaultPrevented || isOutside(event)) return;
    if (event.isComposing || event.keyCode === 229) return;
    if (findOpen) {
      event.preventDefault();
      closeFind();
      return;
    }
    if (!busy) return;
    const target = event.target as Node | null;
    if (target && target !== document.body && !logElement?.contains(target)) return;
    // 会話の中の入力欄 (質問の自由記述) で押した Esc で、ターンを止めない
    if (target instanceof Element && target.closest('input, textarea')) return;
    event.preventDefault();
    interrupt();
  }

  // Cmd+F (macOS 以外は Ctrl+F) で開き、Cmd+G / Cmd+Shift+G で次 / 前へ。
  // ネイティブメニューは Cmd+F / Cmd+G を持たないので、keydown がそのまま届く。
  // 入力欄の ACE も Cmd+F を自分の検索に使うので、capture で先に拾う
  function handleWindowKeydown(event: KeyboardEvent) {
    if (!active || event.altKey || (isMac ? !event.metaKey || event.ctrlKey : !event.ctrlKey || event.metaKey) || isOutside(event)) return;
    const key = event.key.toLowerCase();
    if (key === 'f' && !event.shiftKey) {
      event.preventDefault();
      event.stopPropagation();
      openFind();
    } else if (key === 'g' && findOpen) {
      event.preventDefault();
      event.stopPropagation();
      stepFind(event.shiftKey ? -1 : 1);
    }
  }

  $effect(() => {
    // 前面に出た時に、裏にいた間に他のタブが上書きしたハイライトを自分の一致に戻す
    if (active && findOpen) paintFind();
  });

  function summarizeInput(name: string, input: Record<string, unknown>): string {
    if (typeof input.command === 'string') return input.command;
    const firstQuestion = Array.isArray(input.questions) ? input.questions[0]?.question : undefined;
    if (typeof firstQuestion === 'string') return firstQuestion;
    if (typeof input.file_path === 'string') return input.file_path;
    if (typeof input.pattern === 'string') return input.pattern;
    if (typeof input.description === 'string') return input.description;
    const json = JSON.stringify(input);
    return json.length > 120 ? json.slice(0, 120) + '…' : json;
  }

  // 会話の中のリンクは外部のアプリで開く。整形済みテキストのコピーボタンもここで受ける
  function handleLogClick(event: MouseEvent) {
    if (handleCopyClick(event)) return;
    const link = (event.target as Element | null)?.closest?.(`a[${LINK_ATTRIBUTE}]`);
    if (!link) return;
    event.preventDefault();
    const href = link.getAttribute(LINK_ATTRIBUTE) ?? '';
    if (isExternalLink(href)) openUrl(href).catch((e) => console.error('Failed to open link:', e));
  }

  onMount(async () => {
    logElement.addEventListener('click', handleLogClick);
    window.addEventListener('keydown', handleWindowKeydown, true);
    window.addEventListener('keydown', handleWindowEscape);
    await setupEditor();
    if (destroyed) {
      editor?.destroy();
      return;
    }

    unlisteners.push(
      await listen<{ id: number; line: string }>('agent_event', (event) => {
        if (event.payload.id !== processId) return;
        let message;
        try {
          message = JSON.parse(event.payload.line);
        } catch (e) {
          note(`Unparseable line: ${event.payload.line.slice(0, 200)}`, 'error');
          return;
        }
        responded = true;
        // 永続セッションの中継が、エージェントの終了を知らせる行 (この後に agent_exit が届く)
        if (message?.type === 'beckwell_session_ended') {
          persistentEnded = true;
          return;
        }
        if (message?.type === 'beckwell_live') persistentReached = true;
        protocol?.handleMessage(message);
      }),
      await listen<{ id: number; line: string }>('agent_stderr', (event) => {
        if (event.payload.id !== processId) return;
        note(event.payload.line.replace(ANSI_ESCAPE, ''), 'error');
      }),
      await listen<{ id: number; code: number | null }>('agent_exit', (event) => {
        if (event.payload.id !== processId) return;
        exitedId = event.payload.id;
        running = false;
        launching = false;
        ready = false;
        busy = false;
        const code = event.payload.code;
        const fresh = persistentFresh;
        persistentFresh = false;
        if (!persistent) {
          note(`${agent} exited (code ${code ?? 'unknown'})`, code === 0 ? 'info' : 'error');
        } else if (persistentEnded) {
          note(`the persistent session has ended on ${target}`);
        } else if (code === 3) {
          // 中継のスクリプトが、繋ぐ先のエージェントが動いていないと答えた
          persistentEnded = true;
          note(`the persistent session is no longer running on ${target}`, 'error');
        } else if (fresh && !persistentReached) {
          // 起動できなかった。接続先にできかけていれば (中継が live を出す前に切れた)、未使用なので終わらせる
          persistentEnded = true;
          note(`could not start a persistent session on ${target} (code ${code ?? 'unknown'})`, 'error');
          if (persistentId) {
            invoke('persistent_session_stop', { target, id: persistentId, onlyUnused: true }).catch((e) =>
              console.error('Failed to end the persistent session:', e),
            );
          }
        } else {
          note(`disconnected from ${target} (code ${code ?? 'unknown'}). The session keeps running there. Press Reconnect to continue.`, 'error');
        }
        // 永続セッションが切れただけなら、タスクは接続先で動き続けているので最後の一覧を残す (繋ぎ直すと再生で置き換わる)
        if (!persistent || persistentEnded) backgroundTasks = [];
      }),
    );

    if (destroyed) {
      unlisteners.forEach((unlisten) => unlisten());
      return;
    }

    // listen の登録後に起動する (起動直後のプロセスの出力を取りこぼさない順)
    await startSession(untrack(() => initialResume) ?? null, untrack(() => (persistent ? initialAttach : undefined)) ?? null);

    // startSession が列を保留にするので、その後に積んで解く。起動できなかった時は列に残り、利用者が送り直せる
    const submit = untrack(() => initialSubmit);
    if (submit && !destroyed) {
      queue.push(createQueued(submit));
      queueHeld = false;
    }
  });

  onDestroy(() => {
    destroyed = true;
    window.removeEventListener('keydown', handleWindowKeydown, true);
    window.removeEventListener('keydown', handleWindowEscape);
    if (stopTimer) clearTimeout(stopTimer);
    clearInterval(clock);
    findObserver?.disconnect();
    // 裏にいる間に閉じられても、このタブの一致がまだ塗られていれば消す
    clearHighlights(findOwner);
    editor?.destroy();
    unlisteners.forEach((unlisten) => unlisten());
    // 起動の応答待ちの間はまだ登録されていないことがあるので、その場合は startSession が応答後に止める
    if (processId) invoke('agent_stop', { id: processId });
    // 永続セッションは、閉じても接続先で動き続ける (止めるのは中継だけ)。
    // ただし、まだ何も送っていないものは、後から繋ぐ理由が無いので終わらせる
    if (persistentId && persistentFresh && !persistentEnded) {
      invoke('persistent_session_stop', { target, id: persistentId, onlyUnused: true }).catch((e) =>
        console.error('Failed to end the persistent session:', e),
      );
    }
  });
</script>

<div
  bind:this={rootElement}
  class="absolute inset-0 z-10 flex flex-col bg-[#231003] text-[#d4d4d4] text-sm"
  style={rect}
  style:visibility={(visible ?? active) ? 'visible' : 'hidden'}
>
  <header class="flex items-center gap-2 px-3 h-10 shrink-0 bg-[#141414] border-b border-[#333] text-xs">
    <div class="flex items-center gap-1 min-w-0 flex-1">
      <span class="shrink-0 px-1.5 py-0.5 rounded bg-[#333] text-[#eee]">{agentLabel}</span>
      {#if remote}
        <span class="shrink-0 px-1.5 py-0.5 rounded bg-[#5a3d14] text-[#eee]">{target}</span>
      {/if}
      {#if persistent}
        <span
          class="shrink-0 px-1.5 py-0.5 rounded bg-[#2f5d3a] text-[#eee]"
          title={persistentId ? `Persistent session ${persistentId}. It keeps running on ${target} when the tab is closed or the connection drops` : 'Persistent session'}
          data-annotate="persistent-badge"
        >Persistent{persistentId ? ` ${persistentId.slice(0, 8)}` : ''}</span>
      {/if}
      {#if sandbox === true}
        <button
          type="button"
          class="shrink-0 px-1.5 py-0.5 rounded bg-[#3c82dc] hover:bg-[#5a98e6] text-[#111] disabled:opacity-60"
          title="Sandbox is enabled. Click to disable it (inside a Git repository this applies to the whole repository; the session restarts and continues)"
          disabled={starting || busy || sandboxChanging || moving}
          onclick={() => changeSandbox(false)}
          data-annotate="sandbox-status"
        >Sandbox</button>
      {:else if sandbox === false}
        <span class="shrink-0 px-1.5 py-0.5 rounded bg-[#c83228] text-white" title="Sandbox is disabled for this directory" data-annotate="sandbox-status">No Sandbox</span>
      {/if}
      {#if permissionMode === 'plan'}
        <span class="shrink-0 px-1.5 py-0.5 rounded bg-[#4a3a8a] text-white" title="Plan mode. Send /plan off to leave it" data-annotate="plan-mode">Plan</span>
      {/if}
      {#if remoteControl}
        <button
          type="button"
          class="shrink-0 px-1.5 py-0.5 rounded bg-[#2f7d5a] hover:bg-[#3a9670] text-white disabled:opacity-60"
          title={remoteControl.url ? `Remote Control (${remoteControl.state}). Click to open ${remoteControl.url}. Send /remote-control off to disconnect` : `Remote Control (${remoteControl.state})`}
          disabled={!remoteControl.url}
          onclick={() => remoteControl?.url && openUrl(remoteControl.url)}
          data-annotate="remote-control"
        >RC</button>
      {/if}
      <!-- バッジはラベルの外に置く。中に置くと、ラベルのどこをクリックしても Sandbox のボタンが押される -->
      <label class="flex items-center gap-1 min-w-0 flex-1">
        <span class="text-[#888]">cwd</span>
        <input
          class="flex-1 min-w-0 bg-[#1e1e1e] border border-[#333] rounded px-2 py-1 text-[#ddd] focus:outline-none focus:border-[#666]"
          bind:value={cwdInput}
          placeholder={remote ? `directory on ${target}` : '~/workspace/...'}
          onkeydown={(e) => e.key === 'Enter' && !persistentLive && startSession()}
        />
      </label>
    </div>
    {#if onToggleTerminal}
      <button
        type="button"
        class="flex items-center justify-center w-8 h-7 rounded disabled:opacity-40 {terminalOpen ? 'bg-[#4a4a4a] hover:bg-[#555] text-white' : 'bg-[#333] hover:bg-[#444] text-[#ccc]'}"
        title={terminalOpen ? 'Close the terminal' : `Open a terminal on ${target} in the working directory of this chat`}
        aria-label={terminalOpen ? 'Close the terminal' : 'Open a terminal'}
        aria-pressed={terminalOpen}
        disabled={!terminalOpen && starting}
        onclick={() => onToggleTerminal(processCwd || reportedCwd || null)}
        data-annotate="toggle-terminal"
      >
        <TerminalIcon />
      </button>
    {/if}
    {#if movableSessionId && onMoveSession}
      <button
        type="button"
        class="px-3 py-1 rounded bg-[#333] hover:bg-[#444] text-[#eee] disabled:opacity-40"
        title="Move this session to another target or directory and continue it there"
        disabled={starting || busy || moving || sending || pendingBatches > 0 || sandboxChanging}
        aria-label="Move…"
        onclick={() => (moveOpen ? (moveOpen = false) : openMove())}
        data-annotate="move-session"
      ><ChatActionIcon name="move" /></button>
    {/if}
    {#if canReconnect}
      <button
        type="button"
        class="px-3 py-1 rounded bg-[#2f5d3a] hover:bg-[#3a7148] text-[#eee] disabled:opacity-40"
        title="Connect again to the persistent session and continue"
        aria-label="Reconnect"
        onclick={reconnect}
        data-annotate="reconnect"
      ><ChatActionIcon name="reconnect" /></button>
    {/if}
    {#if persistent && persistentId && !persistentEnded}
      <button
        type="button"
        class="px-3 py-1 rounded bg-[#333] hover:bg-[#444] text-[#eee] disabled:opacity-40"
        title="Stop the agent on {target} and end this persistent session"
        disabled={starting || moving}
        aria-label="End"
        onclick={endPersistent}
        data-annotate="end-persistent"
      ><ChatActionIcon name="end" /></button>
    {/if}
    <!-- ⋮ メニュー (要約バーの表示、モデルの切り替え、Restart)。
         切れている間は Start を出さない (押すと、繋ぎ直せる永続セッションを終わらせて新しく始めてしまう) -->
    <ChatMenu
      {models}
      {model}
      onModelChange={changeModel}
      modelDisabled={moving}
      {summaryBar}
      summaryAvailable={summaryAvailable && onToggleSummaryBar !== undefined}
      onToggleSummaryBar={() => onToggleSummaryBar?.()}
      showRestart={!canReconnect}
      restartLabel={running ? 'Restart' : 'Start'}
      restartTitle={persistent && persistentId && !persistentEnded ? 'End this persistent session and start a new one' : undefined}
      restartDisabled={starting || moving}
      onRestart={() => startSession(null, null, true)}
    />
  </header>

  {#if moveOpen && movableSessionId}
    <div class="flex items-center gap-2 px-3 py-1.5 shrink-0 bg-[#1a1208] border-b border-[#333] text-xs" data-annotate="move-panel">
      <span class="text-[#888]">Move to</span>
      <select class="bg-[#1e1e1e] border border-[#333] rounded px-2 py-1 text-[#ddd]" bind:value={moveTarget} disabled={moving}>
        {#each moveTargets as choice (choice.name)}
          <option value={choice.name}>{choice.name}</option>
        {/each}
      </select>
      <input
        class="flex-1 min-w-0 bg-[#1e1e1e] border border-[#333] rounded px-2 py-1 text-[#ddd] focus:outline-none focus:border-[#666]"
        bind:value={moveCwd}
        disabled={moving}
        placeholder="directory of the cloned repository (empty: the default directory of the target)"
        onkeydown={(e) => e.key === 'Enter' && moveSession()}
      />
      <button
        type="button"
        class="px-3 py-1 rounded bg-[#3c82dc] hover:bg-[#5a98e6] text-[#111] disabled:opacity-40"
        disabled={!moveTarget || moving || busy || starting || sending || pendingBatches > 0 || sandboxChanging}
        onclick={moveSession}
      >{moving ? 'Moving…' : 'Move'}</button>
      <button type="button" class="px-2 py-1 rounded hover:bg-[#333] text-[#aaa]" disabled={moving} onclick={() => (moveOpen = false)}>Cancel</button>
    </div>
    {#if moveError}
      <div class="px-3 py-1 shrink-0 bg-[#1a1208] border-b border-[#333] text-xs text-red-400 whitespace-pre-wrap">{moveError}</div>
    {/if}
  {/if}

  {#if session || usage}
    <div class="flex gap-4 px-3 py-1 shrink-0 bg-[#1a1208] border-b border-[#333] text-[11px] text-[#999] font-mono truncate">
      {#if session}
        <span>session {session.sessionId.slice(0, 8)}</span>
        <span>{session.model}</span>
        <span>{session.detail}</span>
      {/if}
      {#if usage}
        <span class="ms-auto">{usage}</span>
      {/if}
    </div>
  {/if}

  <div class="relative flex-1 min-h-0 flex flex-col">
    {#if findOpen}
      <!-- Esc は検索バー全体で受ける (前 / 次のボタンにフォーカスが移った後でも閉じられるように) -->
      <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
      <div class="absolute top-2 right-4 z-10 flex items-center gap-1 rounded border border-[#444] bg-[#1e1e1e] px-2 py-1 text-xs shadow-lg" data-annotate="find-bar" role="search" onkeydown={handleFindKeydown}>
        <input
          bind:this={findInput}
          bind:value={findQuery}
          class="w-56 bg-[#141414] border border-[#333] rounded px-2 py-1 text-[#ddd] focus:outline-none focus:border-[#666]"
          placeholder="Find in conversation"
          spellcheck="false"
          oninput={(event) => {
            // bind:value の更新より先に呼ばれることがあるので、入力欄の値を直接読む
            findQuery = event.currentTarget.value;
            runFind(true);
          }}
        />
        <span class="min-w-14 text-center font-mono {findQuery && findCount === 0 ? 'text-red-400' : 'text-[#999]'}">
          {findQuery ? `${findCount ? findIndex + 1 : 0}/${findCount}${findTruncated ? '+' : ''}` : ''}
        </span>
        <button type="button" class="px-1.5 py-0.5 rounded hover:bg-[#333] text-[#ccc] disabled:opacity-40" title="Previous (Shift+Enter)" disabled={findCount === 0} onclick={() => stepFind(-1)}>↑</button>
        <button type="button" class="px-1.5 py-0.5 rounded hover:bg-[#333] text-[#ccc] disabled:opacity-40" title="Next (Enter)" disabled={findCount === 0} onclick={() => stepFind(1)}>↓</button>
        <button type="button" class="px-1.5 py-0.5 rounded hover:bg-[#333] text-[#ccc]" title="Close (Esc)" onclick={closeFind}>✕</button>
      </div>
    {/if}
    <div class="flex-1 overflow-y-auto px-4 py-3 space-y-3" bind:this={logElement} onscroll={handleLogScroll}>
      {#if avatar}
        <!-- 接続先のアバター (CYBERNEURA-DEV-1146)。会話を消しても残る。読み込みに失敗した時はページがタブの表示と一緒に外す -->
        <img src={avatar} alt={target} title={target} class="w-16 h-16 rounded-lg object-cover" referrerpolicy="no-referrer" draggable="false" data-find-ignore />
      {/if}
      {#each items as item, itemIndex}
        {#if item.kind === 'user'}
          <div class="flex justify-end">
            <Markdown text={item.text} class="max-w-[80%] rounded-lg px-3 py-2 bg-[#3a2a12]" />
          </div>
        {:else if item.kind === 'text'}
          <!-- 応答を Markdown のままコピーするボタン (CYBERNEURA-DEV-1513)。ストリーミング中も出す (切断で確定の
               イベントが届かず streaming のまま残った応答もコピーできるように。押した時点までの文をコピーする) -->
          <div class="reply-block">
            <Markdown text={item.text} streaming={item.streaming} class="leading-relaxed {item.streaming ? 'opacity-80' : ''}" onRender={() => scrollToBottom()} />
            <CopyMarkdownButton text={item.text} />
          </div>
        {:else if item.kind === 'thinking'}
          {#if item.text}
            <details class="text-[#8a8a8a] text-xs">
              <summary class="cursor-pointer select-none">thinking{item.streaming ? '…' : ''}</summary>
              <div class="mt-1 whitespace-pre-wrap break-words italic">{item.text}</div>
            </details>
          {/if}
        {:else if item.kind === 'tool_use'}
          <details class="rounded border border-[#3a3a3a] bg-[#1a1a1a] text-xs">
            <summary class="flex items-start gap-2 px-3 py-1.5 cursor-pointer select-none">
              <span class="shrink-0 font-semibold text-[#e0b36a]">{item.name}</span>
              <!-- 1 行に収まらなければ 3 行まで折り返し、それを超えた分だけ省略する -->
              <span class="min-w-0 line-clamp-3 wrap-anywhere font-mono text-[#aaa]">{summarizeInput(item.name, item.input)}</span>
              <span class="ms-auto shrink-0 {item.result === null ? 'text-[#777]' : item.isError ? 'text-red-400' : 'text-emerald-400'}">
                {item.result === null ? 'running' : item.isError ? 'error' : 'done'}
              </span>
            </summary>
            <div class="code-block">
              <pre class="px-3 py-2 border-t border-[#333] overflow-x-auto text-[#bbb]">{JSON.stringify(item.input, null, 2)}</pre>
              <button type="button" class={COPY_BUTTON_CLASS} title="Copy" aria-label="Copy"></button>
            </div>
            {#if item.result !== null}
              <div class="code-block">
                <pre class="px-3 py-2 border-t border-[#333] overflow-x-auto max-h-64 {item.isError ? 'text-red-300' : 'text-[#9c9]'}">{item.result}</pre>
                <button type="button" class={COPY_BUTTON_CLASS} title="Copy" aria-label="Copy"></button>
              </div>
            {/if}
          </details>
        {:else if item.kind === 'permission'}
          <div class="rounded border px-3 py-2 text-xs {item.decision ? 'border-[#3a3a3a] bg-[#1a1a1a] text-[#888]' : 'border-amber-500 bg-[#2a1f0a]'}">
            <div class="flex items-start gap-2">
              <span class="shrink-0 font-semibold">Permission: {item.toolName}</span>
              <span class="min-w-0 line-clamp-3 wrap-anywhere font-mono text-[#aaa]">{item.description || summarizeInput(item.toolName, item.input)}</span>
              {#if item.decision}
                <span class="ms-auto shrink-0 {item.decision === 'allow' ? 'text-emerald-400' : item.decision === 'deny' ? 'text-red-400' : 'text-[#888]'}">{item.decision === 'allow' ? 'allowed' : item.decision === 'deny' ? 'denied' : 'cancelled'}</span>
              {:else}
                <div class="ms-auto flex gap-2 shrink-0">
                  <button type="button" class="px-3 py-1 rounded bg-emerald-700 hover:bg-emerald-600 text-white" title="Allow" aria-label="Allow" onclick={() => respondPermission(item, 'allow')}><ChatActionIcon name="confirm" /></button>
                  <button type="button" class="px-3 py-1 rounded bg-[#444] hover:bg-[#555] text-white" title="Deny" aria-label="Deny" onclick={() => respondPermission(item, 'deny')}><ChatActionIcon name="decline" /></button>
                </div>
              {/if}
            </div>
            <div class="code-block mt-2">
              <pre class="overflow-x-auto max-h-48 text-[#bbb]">{JSON.stringify(item.input, null, 2)}</pre>
              <button type="button" class={COPY_BUTTON_CLASS} title="Copy" aria-label="Copy"></button>
            </div>
          </div>
        {:else if item.kind === 'question'}
          <QuestionCard {item} onAnswer={(answers) => answerQuestion(item, answers)} />
        {:else if item.kind === 'result'}
          <div class="text-[11px] text-[#777] font-mono">
            {item.summary}{#if item.at !== null && itemIndex === lastResultIndex}<span data-find-ignore title={new Date(item.at).toLocaleString()}>{' · '}{formatElapsed(item.at, now)}</span>{/if}
          </div>
        {:else if item.kind === 'note'}
          <div class="text-xs font-mono {item.level === 'error' ? 'text-red-400' : 'text-[#777]'}">{item.text}</div>
        {:else if item.kind === 'command'}
          <div class="rounded border border-[#3a3a3a] bg-[#1b1b1b] px-3 py-2 text-xs" data-annotate="command-result">
            <div class="font-mono text-[#9ab]">{item.command}{item.output === null ? ' …' : ''}</div>
            {#if item.output}
              <Markdown text={item.output} class="mt-1 leading-relaxed" onRender={() => scrollToBottom()} />
            {/if}
          </div>
        {/if}
      {/each}
      {#if showActivity}
        <div class="activity flex items-center gap-2 text-xs" role="status" aria-label={activityText} data-find-ignore>
          <span class="sparkle" aria-hidden="true">✦</span>
          <span aria-hidden="true">
            {#each Array.from(activityText) as char, index}
              <span class="wave" style:animation-delay="{index * 70}ms">{char === ' ' ? '\u00a0' : char}</span>
            {/each}
          </span>
        </div>
      {/if}
      {#if showRunningSessions}
        <div class="rounded border border-[#2f5d3a] bg-[#1a1a1a] text-xs" data-annotate="running-sessions" data-find-ignore>
          <div class="px-3 py-1.5 border-b border-[#333] text-[#999]">Connect to a persistent session running on {target}</div>
          <div class="max-h-72 overflow-y-auto">
            {#each runningSessions as other (other.id)}
              <div class="flex items-center hover:bg-[#2a2a2a]">
                <button
                  type="button"
                  class="flex flex-1 min-w-0 items-center gap-3 px-3 py-1.5 text-left disabled:opacity-40"
                  disabled={starting}
                  onclick={() => attachSession(other)}
                >
                  <span class="flex-1 min-w-0 truncate {other.title ? '' : 'text-[#777]'}">{other.title || '(no messages yet)'}</span>
                  <span class="shrink-0 max-w-48 truncate text-[#888]">{other.cwd}</span>
                  {#if other.updatedAt !== null}
                    <span class="shrink-0 text-[#888]">{formatAge(other.updatedAt, Date.now() / 1000)}</span>
                  {/if}
                  <span class="shrink-0 font-mono text-[#666]">{other.id.slice(0, 8)}</span>
                </button>
                <button
                  type="button"
                  class="shrink-0 px-2 py-1.5 text-[#888] hover:text-red-400 disabled:opacity-40"
                  title="End this persistent session"
                  disabled={starting}
                  onclick={() => endRunningSession(other.id)}
                >✕</button>
              </div>
            {/each}
          </div>
        </div>
      {/if}
      {#if showPastSessions}
        <SessionPicker bind:this={sessionPicker} sessions={pastSessions} summaries={sessionSummaries} disabled={starting} onResume={resumeSession} onLeave={focusInput} />
      {/if}
    </div>
  </div>

  {#if queue.length > 0}
    <MessageQueue {queue} held={queueHeld} onEdit={editQueued} onMerge={mergeQueued} onRemove={removeQueued} onResume={resumeQueue} />
  {/if}

  <div class="flex shrink-0 border-t border-[#444]">
    <div class="relative flex-1 min-w-0 h-[100px]">
      <div class="w-full h-full" bind:this={editorElement}></div>
      <!-- 入力欄のタブ (CYBERNEURA-DEV-1486)。あまり使わないので右下に小さく、普段は薄く出す。
           番号はタブが 2 つ以上の時だけ。空のタブは離れた時に閉じる -->
      <div class="absolute bottom-1 right-4 z-10 flex items-center gap-0.5 rounded bg-[#272822]/80 px-0.5 text-[10px] leading-none opacity-50 hover:opacity-100 focus-within:opacity-100 transition-opacity" data-annotate="input-tabs">
        {#if inputTabs.slots.length > 1}
          {#each inputTabs.slots as _, index (index)}
            <button
              type="button"
              class="min-w-4 h-4 px-1 rounded {index === inputTabs.active ? 'bg-[#5a3d14] text-white' : 'text-[#aaa] hover:bg-[#444]'} disabled:opacity-40"
              title="Input tab {index + 1}"
              aria-label="Input tab {index + 1}"
              aria-pressed={index === inputTabs.active}
              disabled={inputTabsLocked}
              onclick={() => selectInputTab(index)}
            >{index + 1}</button>
          {/each}
        {/if}
        <button
          type="button"
          class="w-4 h-4 rounded text-[#aaa] hover:bg-[#444] hover:text-white disabled:opacity-40"
          title="New input tab: write something else and switch back later (an empty tab closes when you leave it)"
          aria-label="New input tab"
          disabled={inputTabsLocked || inputTabs.slots.length >= MAX_INPUT_TABS}
          onclick={newInputTab}
        >+</button>
      </div>
    </div>
    {#if busy}
      <!-- 応答待ちの間も入力は受け付け、Queue (または Cmd+Enter) で列に積む -->
      <div class="flex flex-col shrink-0">
        <button
          type="button"
          class="flex-1 px-4 bg-[#7a2a1e] hover:bg-[#8f3424] text-white disabled:opacity-40"
          title={stopping ? 'Stopping…' : 'Stop the response (Esc)'}
          aria-label={stopping ? 'Stopping…' : 'Stop'}
          disabled={stopping}
          onclick={interrupt}
        ><ChatActionIcon name={stopping ? 'stopping' : 'stop'} /></button>
        <button
          type="button"
          class="flex-1 px-4 bg-[#5a3d14] hover:bg-[#6d4a19] text-white disabled:opacity-40"
          title={`Queue the message. It is sent when the agent is idle (${isMac ? '⌘' : 'Ctrl+'}Enter)`}
          aria-label="Queue"
          disabled={starting || !input.trim()}
          onclick={send}
        ><ChatActionIcon name="queue" /></button>
      </div>
    {:else}
      <button
        type="button"
        class="shrink-0 flex items-center justify-center px-4 bg-[#5a3d14] hover:bg-[#6d4a19] text-white disabled:opacity-40"
        title={`Send (${isMac ? '⌘' : 'Ctrl+'}Enter)`}
        aria-label="Send"
        disabled={!running || !ready || starting || moving || !input.trim()}
        onclick={send}
      ><ChatActionIcon name="send" /></button>
    {/if}
  </div>

  {#if backgroundTasks.length > 0}
    <BackgroundTasks tasks={backgroundTasks} onClose={focusInput} />
  {/if}
</div>

<style>
  .activity {
    color: #c9a56a;
  }

  /* 1 文字ずつ時間をずらして、少し持ち上げて濃くする */
  .wave {
    display: inline-block;
    opacity: 0.45;
    animation: wave 1.8s ease-in-out infinite;
  }

  @keyframes wave {
    0%, 40%, 100% {
      transform: translateY(0);
      opacity: 0.45;
    }
    20% {
      transform: translateY(-1.5px);
      opacity: 1;
    }
  }

  .sparkle {
    display: inline-block;
    animation: twinkle 1.4s ease-in-out infinite;
  }

  @keyframes twinkle {
    0%, 100% {
      opacity: 0.3;
    }
    50% {
      opacity: 1;
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .wave,
    .sparkle {
      animation: none;
    }
  }
</style>
