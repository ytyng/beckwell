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

  // launcher: the screen for choosing what to open / chat: a chat that talks JSON with Claude Code / terminal: an xterm shell
  type TabKind = 'launcher' | 'chat' | 'terminal';
  // agent is the agent started in a chat tab (not used by other kinds of tab).
  // presetMessage is the text put in the chat tab's input box from the start (the --preset-message command-line option)
  // agentState is the state of the chat tab's agent (the tab bar indicator and color). Not saved
  // resume / notes are, for a chat tab moved over from another target, the ID of the session to continue and the notes shown first
  // side is the sub-terminal opened to the right of the tab (shellId is the start_shell ID, width is the pane width). Whether it is open is per tab
  type SideInfo = { shellId: number; generation: number; cwd: string | null; width: number };
  // autoTitle / summary are the tab name and summary set by the LLM (tabSummary in config.yaml; tab-summary.ts). If there is a name, it is shown instead of title.
  // userTitle is the name the user gave by double-clicking the tab (CYBERNEURA-DEV-1512). It takes priority over autoTitle and is never rewritten automatically.
  // The --title command-line option also goes here. userSummary is the summary given with --summary; it takes priority over summary and is never rewritten automatically
  // draftId is the ID of the chat tab's draft record (chat/drafts.ts).
  // attach is the ID of the persistent session a reopened chat tab connects to first. terminalAgent is what the terminal tab started (used when reopening)
  // submitMessage is text sent automatically after opening (--submit). Not written to tabs.json, so it is not sent twice when reopened
  type TabInfo = { id: number; title: string; kind: TabKind; target: string; agent: ChatAgent; presetMessage?: string; submitMessage?: string; cwd?: string; agentState?: AgentState; resume?: string; attach?: string; notes?: TransferNote[]; model?: string; persistent?: boolean; side?: SideInfo; autoTitle?: string; userTitle?: string; summary?: string; userSummary?: string; terminalAgent?: Agent; draftId?: string };
  // A tab the command line asked to open (Rust's cli::TabRequest)
  type CliTabRequest = TabSpec & { message: string | null; submit: boolean; cwd: string | null; title: string | null; summary: string | null };
  // startPromise: sending close_shell before start_shell finishes registering does nothing and leaves an orphan PTY, so closing waits for it
  type TerminalResources = { terminal: TerminalSession; editorSession: any; startPromise: Promise<void> };

  // The menu accelerators differ between macOS and other platforms (Rust's build_menu)
  const isMac = typeof navigator !== 'undefined' && /Mac|iPhone|iPad/.test(navigator.platform);

  let terminalHost: HTMLDivElement;
  // The left column that holds the tab contents (the width without the sub-terminal)
  let mainElement: HTMLDivElement;
  let editorElement: HTMLDivElement;
  let ace: any;
  let editor: any;
  // An empty session plugged into the input area while no terminal tab is in front (so it does not refer to a closed tab's session)
  let idleEditorSession: any;

  let tabs = $state<TabInfo[]>([]);
  // The order in which tab contents (chat tabs, the new-tab screen, sub-terminals) are placed. ID order, not tab bar order.
  // When reordering moves elements around in the DOM, WebKit drops the input box focus and the conversation scroll position.
  // A new tab's ID is always the largest, so adding one does not move existing elements
  const contentTabs = $derived([...tabs].sort((a, b) => a.id - b.id));
  /// The Settings screen (Settings… in the app menu, Cmd+,. CYBERNEURA-DEV-1302)
  let showSettings = $state(false);
  let showAbout = $state(false);
  // Third-Party Licenses in the app menu (THIRD-PARTY-NOTICES.txt). Treated like the About screen
  let showLicenses = $state(false);
  // Confirmation before closing a chat tab that still has unsent text (CYBERNEURA-DEV-1368). id is the tab being closed
  // unsaved is while we could not write the draft to the record (localStorage unavailable or over quota), so we say so and ask again
  let closeConfirm = $state<{ id: number; unsaved?: boolean } | null>(null);
  // Avatar per target (the img src: a URL or a data URL). Re-read every time a tab is opened (to pick up config.yaml changes).
  // A src that failed to load goes into brokenAvatars, and that tab falls back to showing the name
  let avatars = $state<Record<string, string | null>>({});
  let brokenAvatars = $state<Record<string, true>>({});
  let activeTabId = $state<number | null>(null);
  const activeTab = $derived(tabs.find((t) => t.id === activeTabId));
  const activeSummary = $derived(tabSummaryOverride(activeTab?.userSummary, activeTab?.summary));
  // Do not let tabs be created until ACE, the event subscriptions and reset_shells / agent_reset are done
  let ready = $state(false);
  let destroyed = false;
  // Initialized from the return value of reset_shells
  let nextTabId = 1;
  let shellGeneration = 0;
  // Initialized from the return value of agent_reset
  let nextAgentProcessId = 1;
  let agentGeneration = $state(0);
  // xterm and ACE instances are kept apart from the state so they are not put into Svelte proxies
  const terminalResources = new Map<number, TerminalResources>();
  // Chat tab components (where dropped files are passed)
  const chatTabs: Record<number, ChatTab | undefined> = {};
  const newTabs: Record<number, NewTab | undefined> = {};
  const unlisteners: UnlistenFn[] = [];
  // Automatic tab names and summaries. Created only when enabled in the settings (read once at startup)
  let summaryConfig = $state<TabSummaryConfig | null>(null);
  // Whether the summary is shown in the row below the tab bar. At startup it comes from tabSummary.display in config.yaml,
  // and the chat tab's ⋮ menu can switch it for this run only (config.yaml is not rewritten).
  // While it is hidden, the summary is shown in the tab's hover description
  let summaryBar = $state(false);
  // Whether the row is actually shown. If tabSummary is disabled the row is not shown, so a summary given on the command line goes in the hover description
  const summaryBarShown = $derived((summaryConfig?.enabled ?? false) && summaryBar);
  let summarizer: TabSummarizer | null = null;
  // Tab names and summaries of chat tabs, remembered per session ID (session-summaries.json).
  // Shown in the list of sessions to continue. What was remembered earlier is still shown after tabSummary is disabled
  let sessionSummaries = $state.raw(new Map<string, SavedSessionSummary>());
  // Tab state for reopening (tab-state.ts). Written, throttled, whenever it changes. Not written while saved tabs are being reopened
  const saver = new SaveScheduler(saveTabState);
  // The restoreTabs setting. If disabled, it is not only not read but also not written (the tabs.json written earlier is left alone)
  let restoreEnabled = true;
  // In a run where the settings could not be read, some saved tab needed the target settings. Do not write in this run
  // (remote tabs cannot be opened and disappear, so writing would drop them from tabs.json. After fixing the settings and restarting, the previous state can be reopened)
  let saveSuspended = false;
  let restoring = false;
  let lastSavedState = '';
  // The chat tab draft record (chat/drafts.ts; localStorage). Unlike tabs.json, it is written even with restoreTabs: false,
  // and kept per target after the tab is closed
  let draftStore: DraftStore = emptyDraftStore();
  let lastDraftStore = '';
  // The record key. Separate per settings file (decided at startup by reading the settings file path)
  let draftKey = DRAFT_STORAGE_KEY;
  // Targets when the settings cannot be read (local is always available)
  const LOCAL_ONLY: TargetInfo[] = [{ name: LOCAL_TARGET, kind: 'local', agents: CHAT_AGENTS, skipPermissions: false }];

  // If destroyed while waiting for the subscription to complete, unsubscribe right away
  async function subscribe(listening: Promise<UnlistenFn>) {
    const unlisten = await listening;
    if (destroyed) unlisten();
    else unlisteners.push(unlisten);
  }

  // Append a tab at the end. If replaceId is given, put it in the position of that tab (the chooser screen) instead
  async function loadAvatar(target: string) {
    if (target === LOCAL_TARGET) return;
    try {
      const src = await invoke<string | null>('target_avatar', { target });
      // Also retry a src that failed to load before when the tab is opened again (so a temporary network failure does not hide it for good)
      if (src) delete brokenAvatars[src];
      avatars[target] = src;
    } catch (e) {
      console.warn(`avatar of ${target}:`, e);
      avatars[target] = null;
    }
  }

  // The avatar shown in the tab bar and at the top of the conversation. undefined when not loaded or broken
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
    // The replaced tab's (the original tab of Move…) sub-terminal is destroyed, so restore the window it widened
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

  // Replace the draft record and write it. Do not write if it is the same as last time (the chat tab's onStateChange is also called during streaming)
  // Returns whether it was written (including when it was the same as last time and did not need writing). Even if it could not be written, it is kept in memory for this run
  function commitDraftStore(next: DraftStore): boolean {
    draftStore = next;
    const text = serializeDraftStore(next);
    if (text === lastDraftStore) return true;
    if (!saveDraftStore(draftStorage(), next, draftKey)) return false;
    lastDraftStore = text;
    return true;
  }

  // The current text of the chat tab's input box. For a tab whose screen is not built yet, the text passed when opening it
  function chatDraft(tab: TabInfo): string | undefined {
    const chat = chatTabs[tab.id];
    return chat ? chat.draftText() : tab.presetMessage;
  }

  // Record the drafts of the open chat tabs. Not throttled like tabs.json; written right away on every change
  // (to lose less on a crash. Writing to localStorage is synchronous and cheap)
  function syncOpenDrafts() {
    if (!ready || destroyed) return;
    commitDraftStore(withOpenDrafts(draftStore, tabs.filter((t) => t.kind === 'chat').map((t) => ({ id: t.draftId ?? '', target: t.target, text: chatDraft(t) }))));
  }

  // If a tab on that target was closed with a draft left in it, take out that text (used by the new-tab screen and the startup tab.
  // Not put into tabs opened from the command line, so the result does not change when used from a script).
  // The text taken out becomes the presetMessage of the tab being opened, and the next syncOpenDrafts writes it to the open side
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

  // When Move… moves a session to another target, it is a continuation of the same conversation, so the user's name and summary are carried over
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

    // Keep the input area draft and undo history separate per tab
    const editorSession = ace.createEditSession(presetMessage, 'ace/mode/markdown');
    editorSession.setUseWrapMode(true);
    // The draft is also restored on reopening, so schedule a save when it changes
    editorSession.on('change', () => saver.schedule());

    // Send the start to Rust without waiting for xterm's open (module loading).
    // Output that arrives before open is buffered by TerminalSession
    const startPromise = terminal.start(shellGeneration, target, agent, cwd);
    terminalResources.set(id, { terminal, editorSession, startPromise });
    // IDs only increase, so a closed tab's number is not reused and display names do not repeat
    // cwd is used when opening the sub-terminal (when the shell's current directory cannot be read)
    addTab({ id, title: target === LOCAL_TARGET ? `Tab ${id}` : target, kind: 'terminal', target, agent: 'claude', cwd, terminalAgent: agent }, replaceId);
    summarizer?.track(id, () => terminal.recentText(CONTENT_LINES));
    void openTerminal(id, terminal, startPromise);
    return id;
  }

  async function openTerminal(id: number, terminal: TerminalSession, startPromise: Promise<void>) {
    try {
      await terminal.open({
        onTitleChange: (title) => setTabTitle(id, title),
        // Scheduling a save on every output is to pick up cd inside the shell (the current directory is read when saving)
        onOutput: () => {
          summarizer?.touch(id);
          saver.schedule();
        },
      });
      if (destroyed) {
        // Already destroyed, so there is no UI. Only clean up the shell that was started
        startPromise.catch(() => {}).then(() => invoke('close_shell', { id }));
        return;
      }
      await startPromise;
    } catch (e) {
      console.error('Failed to start shell:', e);
      removeTab(id);
      // In case it failed after registration finished, clean up on the Rust side too (does nothing if not registered)
      startPromise.catch(() => {}).then(() => invoke('close_shell', { id }));
    }
  }

  async function windowRect(): Promise<Rect> {
    const appWindow = getCurrentWindow();
    const [position, size] = await Promise.all([appWindow.outerPosition(), appWindow.outerSize()]);
    return { x: position.x, y: position.y, width: size.width, height: size.height };
  }

  // Turn the window's outer size (including the title bar) into a rect. setSize takes the inner size, so pass it minus the difference from the outer size.
  // When shrinking, shrink first and then move (moving while still wide pushes it off screen, and the OS repositions it)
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

  // Widening and restoring the window are done one at a time through this queue (so that when opened from another tab in a row, or opened right after closing,
  // we do not read the window size in the middle of the previous operation and widen or restore to the wrong size)
  let windowQueue: Promise<unknown> = Promise.resolve();
  function serializeWindow<T>(task: () => Promise<T>): Promise<T> {
    const next = windowQueue.catch(() => {}).then(task);
    windowQueue = next;
    return next;
  }

  // Tabs that are being opened (side is not set until the window has finished widening, so remember them separately to avoid opening twice)
  const openingSide = new Set<number>();
  // The tab the window was widened for the sub-terminal, and the window before and after widening. Only one tab's worth is widened;
  // opening on another tab while widened splits instead of widening. Restored when the widened tab's sub-terminal is closed (also when the tab itself is closed
  // or replaced by Move…)
  let widening: { tabId: number; original: Rect; applied: Rect } | null = null;

  // Open a sub-terminal to the right of the tab (chat tabs and terminal tabs). When cwd is undefined, the terminal tab's
  // shell's current directory (local only), or the directory it was opened in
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
        // A maximized or full-screen window cannot be widened, so split
        if (widening || !monitor || maximized || fullscreen || !tabs.some((t) => t.id === tabId)) return splitPaneWidth(contentWidth);
        const { position, size } = monitor.workArea;
        const plan = planSidePane(original, { x: position.x, y: position.y, width: size.width, height: size.height }, contentWidth, scale);
        if (plan.kind === 'widen') {
          await setWindowRect(plan.window);
          // The OS may adjust the size, so remember the actual size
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

  // If tabId is the tab that widened the window, restore the window (not if the user has changed the size)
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

  // Drag the border to change the sub-terminal width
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

  // Rust holds the requests, and taking them removes them. However many times the notification (cli_request) arrives, the same tab is not opened twice
  async function openPendingCliRequests() {
    const requests = await invoke<CliTabRequest[]>('take_cli_requests');
    if (!destroyed) requests.forEach(openCliRequest);
  }

  // Tab name editing (CYBERNEURA-DEV-1512). Double-clicking a tab shows an input box inside the tab.
  // Confirmed on Enter or on leaving the input box, cancelled with Esc. Clearing it removes the user's name and goes back to the automatic name
  let renamingTabId = $state<number | null>(null);
  let renameValue = $state('');
  // The text first put in the input box. If confirmed on an unnamed tab without changing anything, the automatic name is not pinned
  let renameInitial = '';
  // The time the user pressed outside the input box. Tells whether a blur came from that or from the app moving the focus
  // (such as moving it to the input box when a chat tab finishes starting)
  let renamePointerAt = 0;
  // The tooltip shown when the pointer is over a background tab (TabTooltip.svelte, CYBERNEURA-DEV-1533).
  // Not shown for the front tab (its summary is visible by looking at it; the front tab keeps the usual title attribute description).
  // Not shown while the name input box is shown either
  let hoveredTab = $state<{ id: number; element: HTMLElement } | null>(null);
  // No tooltip while a tab is being dragged (other tabs can get mouseenter even during capture)
  let tabDragging = $state(false);
  const tooltipTab = $derived(
    hoveredTab && !tabDragging && hoveredTab.id !== activeTabId && hoveredTab.id !== renamingTabId
      ? tabs.find((t) => t.id === hoveredTab!.id)
      : undefined,
  );
  // When other tabs' names or the front tab change, tab widths change and the position the tooltip points at shifts, so use this as a trigger to reposition
  const tabBarLayoutKey = $derived(
    [activeTabId, ...tabs.map((t) => `${t.id}:${tabNameOverride(t.userTitle, t.autoTitle) ?? t.title}:${t.agentState ?? ''}`)].join('\u0000'),
  );
  /** The tab description (the front tab's title attribute). The user's name goes first so it can be read even when truncated */
  function tabHoverText(tab: TabInfo, hasAvatar: boolean): string {
    const hover = tabHoverTitle(tab.title, tab.target, hasAvatar);
    return tabTitle(tab.userTitle ? `${tab.userTitle}\n${hover}` : hover, tab.agentState === 'needs-answer');
  }
  /**
   * The tooltip heading. The name shown in the tab bar (the user's name or the LLM's name) first, and the original title (with the target) on the next line.
   * Unlike the title attribute (tabHoverText), the LLM's name is also put first because the main use on background tabs is reading truncated names
   */
  function tabTooltipTitle(tab: TabInfo, hasAvatar: boolean): string {
    const hover = tabHoverTitle(tab.title, tab.target, hasAvatar);
    const name = tabNameOverride(tab.userTitle, tab.autoTitle);
    return tabTitle(name && name !== hover ? `${name}\n${hover}` : hover, tab.agentState === 'needs-answer');
  }
  function hideTabTooltip() {
    hoveredTab = null;
  }
  // If a drag starts while a name is being edited, confirm it (Chromium sometimes does not move the focus to the pressed button and does not blur,
  // and when the tab being edited moves in the DOM through reordering, WebKit loses the focus without firing blur)
  function startTabDrag() {
    tabDragging = true;
    hoveredTab = null;
    finishRenameTab(true);
  }

  // Pressing a tab takes the focus away (WebKit to body, Chromium = Windows' WebView2 to the pressed button). On a click
  // the tab comes to the front and its input box takes the focus back, but a drag does not bring it to the front, so move the focus to the front tab's input box
  // (otherwise typed characters are lost, and Esc is ignored by the chat tab as a key from outside the tab)
  function endTabDrag() {
    tabDragging = false;
    const focused = document.activeElement;
    const lost = focused === null || focused === document.body || (focused instanceof HTMLElement && focused.closest('[data-tab-id]') !== null);
    if (lost && activeTabId !== null && !closeConfirm && !showSettings && !showAbout && !showLicenses) focusTabInput(activeTabId);
  }

  function startRenameTab(id: number) {
    const tab = tabs.find((t) => t.id === id);
    // The new-tab screen is replaced by another tab on Open and is not saved, so it gets no name
    if (!tab || tab.kind === 'launcher') return;
    renameValue = tab.userTitle ?? shownTitle(id);
    renameInitial = renameValue;
    renamingTabId = id;
  }

  // restoreFocus only when finished with Enter / Esc / Tab. When the user pressed outside, or a confirmation dialog or the like took the focus,
  // do not take the focus away from there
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
    // Return to the input box of the tab used before editing (if the focus falls to body, keys reach no tab)
    if (restoreFocus && id === activeTabId) focusTabInput(id);
  }

  // Move the focus to the front tab's input (the chat tab's input box, the new-tab screen, the terminal input area).
  // A tab that has just come to the front is still hidden and cannot take focus, but in that case the tab itself focuses when it comes to the front
  function focusTabInput(id: number) {
    const tab = tabs.find((t) => t.id === id);
    if (tab?.kind === 'chat') chatTabs[id]?.focusInput();
    else if (tab?.kind === 'launcher') newTabs[id]?.focus();
    else if (tab?.kind === 'terminal') editor?.focus();
  }


  // Also show the user's name and given summary right away in the list of sessions to continue (without waiting for summary generation,
  // and even when tabSummary is disabled). Without a given summary, the remembered summary is kept. With only a summary and no name, write an empty name
  // (the previous name stays). Before the first message there is no session ID so it cannot be written; it is called again on every chat tab onStateChange
  // (written when the ID appears or changes with /clear). The same ID, name and summary are not written twice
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

  // When the name is removed, also remove the user's name written to the session list (going back to the LLM's name if there is one).
  // Only while the name in the list is still the user's name (if another tab's summary has rewritten it since, leave it alone)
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

  // On leaving the input box. If the user pressed outside or left the window, confirm. Only when the app moved the focus to the input box (ACE) on its own,
  // as when a chat tab finishes starting, go back to the name input box and let editing continue (do not confirm a half-typed name).
  // Otherwise (when a dialog such as the close confirmation or Settings took the focus) confirm and leave it to the dialog
  // (going back would make the dialog take it back, and the focus would keep being fought over)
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

  // The names shown in the tab bar (passed so it makes names that do not clash with other tabs)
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
        // The session ID is the one at the time the content was taken (so a /clear or a switch to another session while waiting for generation does not mix them up)
        if (!result.error && result.key) {
          // For a tab where the user gave a name or summary, show that in the list of sessions to continue too (do not overwrite it with the LLM's)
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

  // Schedule a save when the tab order, the front tab, or the items used for reopening change (things like the waiting-for-answer mark are not saved)
  $effect(() => {
    void tabs.map((t) => [t.id, t.kind, t.target, t.cwd, t.autoTitle, t.userTitle, t.summary, t.userSummary, t.side?.cwd]);
    void activeTabId;
    untrack(() => {
      saver.schedule();
      syncOpenDrafts();
    });
  });

  // If the tab changes while the confirmation is shown (a menu or a click on another tab), withdraw the confirmation
  $effect(() => {
    if (closeConfirm && activeTabId !== closeConfirm.id) closeConfirm = null;
  });

  // The state of one tab saved for reopening. For a chat tab whose screen is not built yet, write the values passed when opening it as they are
  async function snapshotTab(tab: TabInfo): Promise<SavedTab> {
    const side: SavedSide | undefined = tab.side ? { cwd: tab.side.cwd } : undefined;
    if (tab.kind === 'launcher') return { kind: 'launcher' };
    if (tab.kind === 'terminal') {
      // For local, the shell's current directory (where it cd'd to). When it cannot be read, and for remote, what was given when opening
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

  // Write the open tabs and the front tab (tab_state.rs). Do not write if the same as last time.
  // Copy the order at the start so that tabs added or removed while reading do not disagree with the front position (fixed by the next save if it changes)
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

  // Reopen the tabs from the last exit. Do not save until all are open (so the file is not overwritten with an intermediate state).
  // Sub-terminals are opened one by one after all tabs are open (only one tab's worth widens the window)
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
    // When moving to another tab (Cmd+1–9, Cmd+Shift+] and so on), confirm the name edit. So that the focus taken by the new tab's input box
    // is not taken as the app moving it on its own and sent back to the name input box
    if (renamingTabId !== null && renamingTabId !== id) finishRenameTab(true);
    if (activeTabId !== null && activeTabId !== id) {
      terminalResources.get(activeTabId)?.terminal.setActive(false);
    }
    activeTabId = id;

    // A chat tab has its own input box and focuses it itself when it comes to the front
    const next = id === null ? undefined : terminalResources.get(id);
    if (next) {
      next.terminal.setActive(true);
      editor.setSession(next.editorSession);
      editor.focus();
    } else {
      editor.setSession(idleEditorSession);
    }
  }

  // The close-tab action (Cmd+W, the tab's ×). If the chat tab's input box has unsent text, ask before closing
  function requestCloseTab(id: number) {
    // If a name is being edited, confirm it first (finish before the close confirmation takes the focus)
    finishRenameTab(true);
    const tab = tabs.find((t) => t.id === id);
    if (!tab) return;
    if (tab.kind === 'chat' && hasDraft(chatDraft(tab))) {
      // Even when the × of a background tab is pressed, bring it to the front so it is visible what is being closed
      activateTab(id);
      closeConfirm = { id };
      return;
    }
    closeTab(id);
  }

  // When Close is chosen in the confirmation. Write the draft to the record before removing the tab; if it cannot be written (localStorage unavailable or
  // over quota), do not close and say so. If chosen again, close (the draft stays in memory for this run only)
  function confirmCloseTab() {
    const pending = closeConfirm;
    if (!pending) return;
    const tab = tabs.find((t) => t.id === pending.id);
    if (tab?.kind === 'chat' && !pending.unsaved) {
      const draft = chatDraft(tab);
      const before = draftStore;
      if (hasDraft(draft) && !commitDraftStore(pushClosedDraft(draftStore, tab.target, draft, tab.draftId))) {
        // Could not write. It is not closed yet, so roll back the in-memory record too (so that, if Cancel is pressed here, a tab opened later
        // does not get a copy of the draft of the tab that stays open)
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
    // Move the focus that was moved to the confirmation back to the input box (so typing can continue). Done after the confirmation has left the screen
    // (while it is shown, the confirmation takes back focus that moves away)
    // When the Settings / About screen is shown, do not go back to the input box behind it
    if (id !== undefined && !showSettings && !showAbout && !showLicenses) void tick().then(() => chatTabs[id]?.focusInput());
  }

  function closeTab(id: number) {
    // The unsent text of the chat tab being closed is kept in the per-target record (removeTab's syncOpenDrafts writes them together)
    const closing = tabs.find((t) => t.id === id);
    if (closing?.kind === 'chat') {
      const draft = chatDraft(closing);
      if (hasDraft(draft)) draftStore = pushClosedDraft(draftStore, closing.target, draft, closing.draftId);
    }
    const resources = terminalResources.get(id);
    removeTab(id);
    // The chat tab's claude stops itself when the component is destroyed
    resources?.startPromise
      .catch(() => {})
      .then(() => invoke('close_shell', { id }));
  }

  // Called both when the shell exits (terminal_exit from Rust) and when a tab is closed.
  // After the last tab is removed, there are no tabs at all (the app does not quit)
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

  // Dragging in the tab bar. Reorders do not happen in rapid succession, so save right away without throttling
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
        // Cmd+W while About is shown closes About (closing the tab behind and stacking a confirmation would make
        // two screens fight over the focus)
        if (showAbout) {
          showAbout = false;
          break;
        }
        // Same for the Third-Party Licenses screen
        if (showLicenses) {
          showLicenses = false;
          break;
        }
        // When there is no tab to close, hide the app, the same as closing the window
        // Cmd+W while the confirmation is shown does not close (so a held key's auto-repeat does not skip past the confirmation)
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
        // Do not open while the close-tab confirmation is shown (two screens would fight over the focus)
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

  // Cmd+1–8 for the Nth tab, Cmd+9 for the last tab (same as browsers)
  // Registered as capture so it is caught before reaching xterm or ACE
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

    // Even if the tab changes, send Enter to the tab it came from and clear that tab's draft.
    // The draft is cleared only after Enter has been accepted, and only if it was not edited while waiting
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

    // Dynamic import of the ACE editor
    ace = await import('ace-builds');
    await import('ace-builds/src-noconflict/mode-markdown');
    await import('ace-builds/src-noconflict/theme-monokai');
    await import('ace-builds/src-noconflict/ext-language_tools');
    await import('ace-builds/src-noconflict/keybinding-vscode');
    if (destroyed) return;

    // Initialize the ACE editor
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

    // Register as an ACE command
    editor.commands.addCommand({
      name: 'sendInput',
      bindKey: { win: 'Ctrl-Enter', mac: 'Command-Enter' },
      exec: sendEditorContent,
    });

    // Add a DOM event listener (to reliably detect Command+Enter)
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
        // When connecting to a remote fails, ssh / kubectl print the reason and exit right away.
        // Removing the tab would make it unreadable, so when it did not exit normally keep it and leave closing to the user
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
    // Requests made before setup finished are opened together when it finishes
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
    // The startupTab setting, and whether to reopen the tabs from the last exit. Targets not in the settings, and combinations that cannot be opened
    // such as Shell in chat, are moved to ones that can be opened (when reopening, tabs that cannot be opened are dropped)
    const settings = await invoke<{ tab: TabSpec | null; restoreTabs: boolean }>('get_startup_settings').catch(() => ({ tab: null, restoreTabs: true }));
    restoreEnabled = settings.restoreTabs;
    const targetList = await invoke<{ targets: TargetInfo[]; error: string | null }>('get_targets').catch((e) => ({ targets: LOCAL_ONLY, error: String(e) }));
    const savedState = restoreEnabled ? parseSavedState(await invoke<string | null>('tab_state_load').catch((e) => (console.warn('tab state:', e), null))) : null;
    // When the settings cannot be read, we cannot tell whether a target was removed or just could not be read, so open the tabs as they are without dropping any
    // (a chat tab stays and shows the start failure; a terminal tab is removed when it fails to start)
    saveSuspended = Boolean(targetList.error) && savedState !== null && needsTargetConfig(savedState);
    if (saveSuspended) console.warn('tab state: not saving in this run because config.yaml could not be read:', targetList.error);
    const restorable = savedState ? (targetList.error ? { tabs: savedState.tabs, active: savedState.active, dropped: [] } : restorableTabs(savedState, targetList.targets)) : null;
    restorable?.dropped.forEach((tab) => console.warn('tab state: not restoring', tab));
    // When started with a tab specified on the command line, open that tab instead of the startup tab (appended after the reopened tabs)
    const cliRequests = await invoke<CliTabRequest[]>('take_cli_requests');
    // Read before opening tabs (tracking starts from the opened tabs). Stays disabled if it cannot be read
    const tabSummary = await invoke<TabSummaryConfig>('get_tab_summary_config').catch(() => null);
    // Do not wait (the list appears after past sessions are read, so this usually arrives before that). What was remembered before it arrives takes priority
    invoke<Record<string, SavedSessionSummary>>('session_summaries_load').then(
      (loaded) => (sessionSummaries = mergeLoadedSessionSummaries(toSavedSessionSummaries(loaded), sessionSummaries)),
      (e) => console.warn('session summaries:', e),
    );
    if (destroyed) return;
    if (tabSummary) setupSummarizer(tabSummary);
    // Restore the drafts of the chat tabs open in the previous run (open in chat/drafts.ts) to the reopened tabs. They can be newer than
    // tabs.json, so for the same tab these are used. Those with nowhere to go (restoreTabs: false, tabs that could not be opened)
    // go to the per-target record and appear in the next chat tab opened on that target
    const restoredTabs = restorable && restorable.tabs.length > 0 ? restorable.tabs : [];
    const restoredChats = restoredTabs.filter((tab): tab is SavedChatTab => tab.kind === 'chat');
    // Tabs in a tabs.json from before this mechanism have no ID, so give them one here
    const restoredDrafts = restoredChats.map((tab) => ({ id: (tab.draftId ??= newDraftId()), target: tab.target, draft: tab.draft }));
    // The record is separate per settings file (a shared key when it cannot be read)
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
    // Requests that arrived between taking them out and becoming ready
    openPendingCliRequests();

    // Set up the file drop event listener
    await subscribe(
      getCurrentWindow().onDragDropEvent((event) => {
        if (event.payload.type === 'drop') {
          // Get the array of dropped file paths
          const paths = event.payload.paths;
          const chatTab = activeTabId === null ? undefined : chatTabs[activeTabId];
          if (chatTab) {
            // Images are copied to tmp and a marker is inserted (ChatTab decides)
            void chatTab.insertPaths(paths);
            return;
          }

          const pathText = paths.map(quotePath).join(' ');
          // The input area points at a tab's draft only while a terminal tab is in front
          if (activeTabId === null || !terminalResources.has(activeTabId)) return;

          // Insert the file paths into the terminal tab's input area
          const currentValue = editor.getValue();
          if (currentValue.trim()) {
            // If there is existing text, append to the end
            editor.setValue(currentValue + ' ' + pathText, -1);
          } else {
            // If empty, insert fresh
            editor.setValue(pathText, -1);
          }

          // Move the cursor to the end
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

<!-- The tooltip is for reading tabs. Hide it when a key is typed, the tab bar scrolls sideways, or the window loses focus
     (scrolling shifts the tab positions and the tooltip would point at nothing. scroll does not bubble, so it is caught with capture on document) -->
<svelte:window onblur={hideTabTooltip} onresize={hideTabTooltip} onkeydowncapture={hideTabTooltip} />
<svelte:document onscrollcapture={hideTabTooltip} />

<svelte:head>
  <link
    rel="stylesheet"
    href="https://cdn.jsdelivr.net/npm/@xterm/xterm@5.5.0/css/xterm.css"
  />
</svelte:head>

<!-- The number sits on the dot that shows the state of the chat tab's agent. Tabs without a number show only the dot -->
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
        <!-- The pointer entering and leaving is only for showing the tooltip (TabTooltip); the buttons inside handle the actions -->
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
            <!-- The tab name input box (CYBERNEURA-DEV-1512). Keys are stopped here and not passed to the tab or input box shortcuts
                 (Cmd+1–9 are caught by the window capture, so they still work while editing) -->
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
              <!-- Shown instead of the target's name. The name stays in the hover description (the parent's title) -->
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
              <!-- The waiting-for-answer badge. Shown as text so it can be told even when the red and green dots are hard to tell apart by color.
                   Placed at a fixed width to the right of the title (not subject to truncate) -->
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
    <!-- The front tab's summary. Fixed to a height of 3 lines, so the height does not change with the summary's length (that would move the terminal's rows).
         What does not fit in 3 lines is cut with an ellipsis and read on hover -->
    <div
      class="h-14 shrink-0 px-3 py-1 text-[11px] bg-[#141414] border-b border-[#333] select-text {activeSummary ? 'text-[#9a9a9a]' : 'text-[#555]'}"
      title={activeSummary ?? ''}
      aria-live="polite"
    >
      <div class="line-clamp-3 leading-4 wrap-anywhere">{activeSummary || 'No summary yet'}</div>
    </div>
  {/if}
  <!-- The terminal and the input area always stay in place at the same size, and the chat tab and new-tab screen are laid over them.
       Showing and hiding the input area depending on the kind of the front tab would change the cols / rows of the terminal behind.
       The overlaid side needs a z-index because ACE's gutter (z-index: 4) shows through on top -->
  <div class="flex flex-1 min-h-0">
    <div class="relative flex flex-col flex-1 min-w-0" bind:this={mainElement} data-annotate="tab-content">
      <div class="relative flex-1 overflow-hidden" style="background-color: {TERMINAL_BG_COLOR};" bind:this={terminalHost}></div>
      <div class="h-[100px] shrink-0 border-t border-[#444]" bind:this={editorElement}></div>
      {#if activeTab?.kind === 'terminal' && !activeTab.side}
        {@const tabId = activeTab.id}
        <!-- Terminal tabs have no header, so the button to open the sub-terminal is laid over the top right (semi-transparent so it is not in the way) -->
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
        <!-- When there are no tabs at all, show the same thing as the new-tab screen (nothing in the tab bar).
             A tab opened here is appended at the end -->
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
    <!-- The column holding all tabs' sub-terminals. Its width is the front tab's. Background tabs' sub-terminals are hidden at their own width
         (matching the column width would change cols every time the tab is switched) -->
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
