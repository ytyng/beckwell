<script lang="ts">
  import { onMount, onDestroy, tick, untrack } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import { listen, type UnlistenFn } from '@tauri-apps/api/event';
  import { getCurrentWindow } from '@tauri-apps/api/window';
  import { TerminalSession, TERMINAL_BG_COLOR, TERMINAL_FONT_SIZE } from '$lib/terminal-session';
  import { showWindowAfterFirstPaint } from '$lib/show-window';
  import ChatTab from '$lib/ChatTab.svelte';
  import SideTerminal from '$lib/SideTerminal.svelte';
  import ToolBar from '$lib/panes/ToolBar.svelte';
  import ToolPane from '$lib/panes/ToolPane.svelte';
  import SubagentList from '$lib/panes/SubagentList.svelte';
  import TaskList from '$lib/panes/TaskList.svelte';
  import FileExplorer from '$lib/projects/FileExplorer.svelte';
  import FilePreview from '$lib/projects/FilePreview.svelte';
  import type { RowSession } from '$lib/projects/project-list';
  import {
    arrange,
    DEFAULT_TOOL_PANE_WIDTHS,
    dropTarget,
    movePane,
    parseLayout,
    resize,
    shellPath,
    widenedPast,
    type Box,
    type Divider,
    type PaneId,
    type PaneLayout,
    type PaneToggles,
    type ToolContext,
    type ToolPaneId,
    type ToolPaneWidths,
  } from '$lib/tool-panes';
  import { quotePath } from '$lib/chat/attachments';
  import NewTab from '$lib/NewTab.svelte';
  import SettingsModal from '$lib/SettingsModal.svelte';
  import AboutModal from '$lib/AboutModal.svelte';
  import LicensesModal from '$lib/LicensesModal.svelte';
  import CloseTabConfirm from '$lib/CloseTabConfirm.svelte';
  import TabTooltip from '$lib/TabTooltip.svelte';
  import { tabDrag } from '$lib/tab-drag';
  import { addToFamily, draggedTabs, dropPlace, familyParts, gatherFamilies, moveFamily } from '$lib/tab-families';
  import { DEFAULT_TAB_POSITION, LEFT_TAB_BAR_WIDTH, SUBAGENT_DOT_TABS, tabSideFor, type TabPosition, type TabSide } from '$lib/tab-position';
  import {
    addToGroups,
    capacityOf,
    clampToGrid,
    DEFAULT_PANE_BREAKPOINTS,
    gridFor,
    groupsOf,
    neighbor,
    regroup,
    slotAt,
    slotAtPoint,
    slotRect,
    slotsForGroup,
    slotsOf,
    type Direction,
    type Grid,
    type PaneBreakpoints,
    type Slot,
  } from '$lib/pane-layout';
  import { AGENT_LABELS, CHAT_AGENTS, DEFAULT_TAB_SPEC, isChatAgent, LOCAL_TARGET, normalizeTabSpec, projectAvailable, type Agent, type TabSpec, type TargetInfo } from '$lib/tab-spec';
  import { ACTIVE_TAB_BG_COLOR, indicatorState, normalizeUserSummary, normalizeUserTitle, subagentDotClasses, tabClasses, tabDotClasses, tabHoverTitle, tabIndicatorLabel, tabLabel, tabNameOverride, tabNumberClasses, tabSummaryOverride, tabSummaryTitle, tabTitle, USER_TITLE_MAX_LENGTH, WAITING_BADGE } from '$lib/tab-bar';
  import { CONTENT_LINES, TabSummarizer, type TabSummaryConfig } from '$lib/tab-summary';
  import { needsTargetConfig, parseSavedState, restorableTabs, SaveScheduler, serializeState, TAB_STATE_VERSION, type SavedChatTab, type SavedSide, type SavedTab } from '$lib/tab-state';
  import type { ChatAgent } from '$lib/chat';
  import { draftStorageKey, DRAFT_STORAGE_KEY, emptyDraftStore, hasDraft, loadDraftStore, newDraftId, pushClosedDraft, reconcileDrafts, saveDraftStore, serializeDraftStore, takeClosedDraft, withOpenDrafts, type DraftStore } from '$lib/chat/drafts';
  import { parseUnsaved, SubagentManager, type PendingApproval, type SubagentInfo, type UnsavedReport } from '$lib/projects/subagents';
  import type { SubagentLink } from '$lib/projects/SubagentBar.svelte';
  import type { TransferNote } from '$lib/chat/transfer';
  import type { AgentState } from '$lib/chat/waiting';
  import type { Attention } from '$lib/chat/attention';
  import { mergeLoadedSessionSummaries, preferUserNaming, toSavedSessionSummaries, withSavedSessionSummary, type SavedSessionSummary } from '$lib/chat/session-summaries';

  // launcher: the screen for choosing what to open / chat: a chat that talks JSON with Claude Code / terminal: an xterm shell
  type TabKind = 'launcher' | 'chat' | 'terminal';
  // agent is the agent started in a chat tab (not used by other kinds of tab).
  // presetMessage is the text put in the chat tab's input box from the start (the --preset-message command-line option)
  // agentState is the state of the chat tab's agent (the tab bar indicator and color). Not saved
  // resume / notes are, for a chat tab moved over from another target, the ID of the session to continue and the notes shown first
  // side is the shell of the tab's terminal pane (shellId is the start_shell ID). It goes on while the pane is hidden. focus: take the focus when it starts.
  // sideCwd is where a reopened tab's shell was; panes are the tool panes opened or closed in this tab; file is the one in its preview pane, below the folder base
  type SideInfo = { shellId: number; generation: number; cwd: string | null; focus: boolean };
  // autoTitle / summary are the tab name and summary set by the LLM (tabSummary in config.yaml; tab-summary.ts). If there is a name, it is shown instead of title.
  // userTitle is the name the user gave by double-clicking the tab (CYBERNEURA-DEV-1512). It takes priority over autoTitle and is never rewritten automatically.
  // The --title command-line option also goes here. userSummary is the summary given with --summary; it takes priority over summary and is never rewritten automatically
  // draftId is the ID of the chat tab's draft record (chat/drafts.ts).
  // attach is the ID of the persistent session a reopened chat tab connects to first. terminalAgent is what the terminal tab started (used when reopening)
  // submitMessage is text sent automatically after opening (--submit). Not written to tabs.json, so it is not sent twice when reopened
  // fromTop shows the resumed conversation from the beginning (--from-top). Not written to tabs.json either: a reopened tab opens at the last message
  type TabInfo = { id: number; title: string; kind: TabKind; target: string; agent: ChatAgent; presetMessage?: string; submitMessage?: string; cwd?: string; agentState?: AgentState; resume?: string; attach?: string; notes?: TransferNote[]; model?: string; persistent?: boolean; askPermissions?: boolean; project?: boolean; subagent?: SubagentInfo; fromTop?: boolean; side?: SideInfo; sideCwd?: string | null; panes?: PaneToggles; file?: { base: string | null; path: string }; autoTitle?: string; userTitle?: string; summary?: string; userSummary?: string; terminalAgent?: Agent; draftId?: string; group?: number };
  // A tab the command line asked to open (Rust's cli::TabRequest)
  type CliTabRequest = TabSpec & { message: string | null; submit: boolean; cwd: string | null; resume: string | null; ask_permissions: boolean; from_top: boolean; title: string | null; summary: string | null };
  // startPromise: sending close_shell before start_shell finishes registering does nothing and leaves an orphan PTY, so closing waits for it
  type TerminalResources = { terminal: TerminalSession; editorSession: any; startPromise: Promise<void> };

  // The menu accelerators differ between macOS and other platforms (Rust's build_menu)
  const isMac = typeof navigator !== 'undefined' && /Mac|iPhone|iPad/.test(navigator.platform);

  let terminalHost: HTMLDivElement;
  // Holds the tab contents. It fills tabArea, with the tool panes laid over it; the contents keep to the box of the chat pane
  let mainElement: HTMLDivElement;
  // The chat pane and the tool panes together (the size that decides the pane count)
  let tabArea: HTMLDivElement;
  let editorElement: HTMLDivElement;
  let ace: any;
  let editor: any;
  // An empty session plugged into the input area while no terminal tab is in front (so it does not refer to a closed tab's session)
  let idleEditorSession: any;

  let tabs = $state<TabInfo[]>([]);
  // The tab of the focused pane. null while an empty pane has the focus, and when there are no tabs
  let activeTabId = $state<number | null>(null);
  const activeTab = $derived(tabs.find((t) => t.id === activeTabId));
  // The order in which tab contents (chat tabs, the new-tab screen, sub-terminals) are placed. ID order, not tab bar order.
  // When reordering moves elements around in the DOM, WebKit drops the input box focus and the conversation scroll position.
  // A new tab's ID is always the largest, so adding one does not move existing elements
  const contentTabs = $derived([...tabs].sort((a, b) => a.id - b.id));

  // Which side the tab bar is on (tab-position.ts). Only classes change with it: the tab elements stay, so a name being edited is kept
  let tabPosition = $state<TabPosition>(DEFAULT_TAB_POSITION);
  let windowWidth = $state(0);
  let tabSide = $state<TabSide>('top');
  const tabsOnLeft = $derived(tabSide === 'left');
  $effect(() => {
    // Whether a sub-agent really is a dot depends on the panes, whose size changes with the side, so it is not used here
    const tabCount = familyEntries.reduce((count, entry) => count + (entry.main === null ? 1 : SUBAGENT_DOT_TABS), 0);
    tabSide = tabSideFor(tabPosition, untrack(() => tabSide), tabCount, windowWidth);
  });

  // Many tabs scroll in the bar (soon on the left: about 20 tabs), so a tab opened at the end would come to the front out of sight
  let tabBarElement = $state<HTMLElement>();
  $effect(() => {
    void tabSide;
    if (activeTabId !== null) tabBarElement?.querySelector(`[data-tab-id="${activeTabId}"]`)?.scrollIntoView({ block: 'nearest', inline: 'nearest' });
  });

  // ---- Split panes (pane-layout.ts) ----
  // The size of the tab area decides the grid (columns x rows).
  // Tabs stay in tab bar order and carry a group number (TabInfo.group). The visible group's tabs fill the panes from the top left
  let paneBreakpoints = $state<PaneBreakpoints>(DEFAULT_PANE_BREAKPOINTS);
  let grid = $state<Grid>({ cols: 1, rows: 1 });
  // The group and slot while an empty pane has the focus (activeTabId is null)
  let emptyPane = $state<{ group: number; slot: Slot } | null>(null);
  const paneCapacity = $derived(capacityOf(grid));
  const split = $derived(paneCapacity > 1);
  const tabGroups = $derived(groupsOf(tabs.map((t) => ({ id: t.id, group: t.group ?? 0 }))));
  const familyEntries = $derived(tabs.map((t) => ({ id: t.id, group: t.group ?? 0, main: (t.subagent && mainTabOf(t.subagent)?.id) ?? null })));
  const tabParts = $derived(familyParts(familyEntries));
  /** A sub-agent right after its main tab is only a dot there */
  const isDot = (id: number) => tabParts.get(id) === 'child' || tabParts.get(id) === 'last';
  /** The tab whose look this one shares: the main tab for a dot, otherwise the tab itself */
  const wholeTabOf = (id: number | null) => (id !== null && isDot(id) ? familyEntries.find((entry) => entry.id === id)?.main : id);
  /** Whether the tab has the background of the front tab: also a main tab whose sub-agent's dot is in front */
  const isHighlighted = (id: number) => wholeTabOf(id) === wholeTabOf(activeTabId);
  // The tabs that Cmd+1–9 count. Dots have no room for a number
  const numberedTabs = $derived(tabs.filter((t) => !isDot(t.id)));
  const visibleGroup = $derived.by(() => {
    if (activeTabId !== null) return tabs.find((t) => t.id === activeTabId)?.group ?? null;
    return emptyPane?.group ?? tabGroups[0]?.key ?? null;
  });
  const paneSlots = $derived(slotsForGroup(tabGroups.find((g) => g.key === visibleGroup)?.ids ?? [], grid));
  const slotOfTab = $derived(new Map([...paneSlots].map(([slot, id]) => [id, slot])));
  const focusedSlot = $derived(activeTabId !== null ? (slotOfTab.get(activeTabId) ?? slotAt(0, 0)) : clampToGrid(emptyPane?.slot ?? slotAt(0, 0), grid));

  // ---- Tool panes (tool-panes.ts) ----
  // The size of tabArea
  let area = $state({ width: 0, height: 0 });
  let toolPaneWidths = $state.raw<ToolPaneWidths>(DEFAULT_TOOL_PANE_WIDTHS);
  const LAYOUT_KEY = 'beckwell:tool-pane-layout';
  let paneLayout = $state.raw<PaneLayout>(parseLayout(storedLayout()));
  // What the chat tabs told (ChatTab's onToolContext)
  let toolContexts = $state.raw<Record<number, ToolContext | undefined>>({});
  // Where the pane being dragged would go
  let paneDrop = $state.raw<Box | null>(null);
  const previews: Record<number, FilePreview | undefined> = {};
  const sideTerminals: Record<number, SideTerminal | undefined> = {};

  function storedLayout(): string | null {
    try {
      return window.localStorage.getItem(LAYOUT_KEY);
    } catch {
      return null;
    }
  }

  function saveLayout() {
    try {
      window.localStorage.setItem(LAYOUT_KEY, JSON.stringify(paneLayout));
    } catch (e) {
      console.warn('pane layout:', e);
    }
  }

  /** The tool panes a tab can have */
  function toolsOf(tab: TabInfo): ToolPaneId[] {
    if (tab.kind === 'launcher') return [];
    if (tab.kind === 'terminal') return ['terminal'];
    return tab.project ? ['files', 'preview', 'terminal', 'subagents', 'background'] : ['files', 'preview', 'terminal', 'background'];
  }

  /** The folder the files pane of a tab shows: null for the projects folder, undefined while it is not known */
  function filesBase(tab: TabInfo): string | null | undefined {
    if (tab.project || tab.subagent) return null;
    const context = toolContexts[tab.id];
    return context?.cwd ?? (context?.settled ? '' : undefined);
  }

  const subagentsOf = (tab: TabInfo) => (tab.project ? tabs.filter((t) => t.subagent && t.subagent.parent === tab.draftId).map(tabLink) : []);
  const tasksOf = (tab: TabInfo) => toolContexts[tab.id]?.backgroundTasks ?? [];

  function toolOpen(tab: TabInfo, id: ToolPaneId): boolean {
    return toolsOf(tab).includes(id) && tab.panes?.[id] === true;
  }

  const openPanes = (tab: TabInfo | undefined) => new Set<PaneId>(['chat', ...(tab ? toolsOf(tab).filter((id) => toolOpen(tab, id)) : [])]);
  const frontPanes = $derived(openPanes(activeTab));
  const frontArrangement = $derived(arrange(paneLayout, frontPanes, area.width, area.height));

  /** Where the contents of a tab go: in the chat pane of the front tab, or (not shown) where they will be when it comes to the front,
   *  so that switching tabs does not change the size of a terminal */
  function chatBox(tab: TabInfo | undefined): Box {
    const boxes = !tab || tab.id === activeTabId || slotOfTab.has(tab.id) ? frontArrangement.boxes : arrange(paneLayout, openPanes(tab), area.width, area.height).boxes;
    return boxes.get('chat')!;
  }

  /** Where a tool pane is. One that is kept but not shown is as large as when it is opened */
  function toolBox(tab: TabInfo, id: ToolPaneId): Box | null {
    return arrange(paneLayout, openPanes(tab).add(id), area.width, area.height).boxes.get(id) ?? null;
  }

  const terminalDetail = ({ target, side }: TabInfo) => [target === LOCAL_TARGET ? '' : target, side?.cwd ?? ''].filter(Boolean).join(': ');

  function setTool(tab: TabInfo, id: ToolPaneId, open: boolean) {
    tab.panes = { ...tab.panes, [id]: open };
  }

  // The only thing the window width does to the panes (CYBERNEURA-DEV-1775): when the window gets wider than the setting, the terminal opens
  // in the chat tabs that show nothing but the chat. Nothing else opens by itself, and a narrower window closes nothing
  let lastWindowWidth = 0;
  $effect(() => {
    const width = windowWidth;
    untrack(() => {
      const widened = widenedPast(lastWindowWidth, width, toolPaneWidths.terminalMinWidth);
      lastWindowWidth = width;
      if (!widened) return;
      for (const tab of tabs) if (tab.kind === 'chat' && openPanes(tab).size === 1) setTool(tab, 'terminal', true);
    });
  });

  function toggleTool(id: ToolPaneId) {
    const tab = activeTab;
    if (!tab) return;
    const open = !toolOpen(tab, id);
    setTool(tab, id, open);
    if (id === 'terminal' && open) void startSide(tab, true);
    void tick().then(() => {
      if (activeTabId !== tab.id) return;
      if (id === 'terminal' && open) sideTerminals[tab.id]?.focus();
      else focusTabInput(tab.id);
    });
  }

  // Tabs whose shell is about to start (the directory is being asked for)
  const startingSides = new Set<number>();

  /** Starts the shell of the terminal pane, in the directory of the tab */
  async function startSide(tab: TabInfo, focus: boolean) {
    if (!ready || tab.side || startingSides.has(tab.id)) return;
    startingSides.add(tab.id);
    let cwd = tab.sideCwd;
    if (cwd === undefined && tab.kind === 'terminal') cwd = await invoke<string | null>('shell_cwd', { id: tab.id }).catch(() => null);
    cwd ??= toolContexts[tab.id]?.cwd ?? tab.cwd ?? null;
    startingSides.delete(tab.id);
    // The tab or the pane can have been closed meanwhile
    const latest = tabs.find((t) => t.id === tab.id);
    if (!latest || destroyed || !toolOpen(latest, 'terminal')) return;
    latest.sideCwd = undefined;
    latest.side = { shellId: nextTabId++, generation: shellGeneration, cwd, focus };
  }

  // The shell starts when the pane is first shown, and in a chat tab only once the directory is known
  $effect(() => {
    const tab = activeTab;
    if (!ready || !tab || tab.side || !toolOpen(tab, 'terminal')) return;
    if (tab.kind === 'chat' && !toolContexts[tab.id]?.settled) return;
    untrack(() => void startSide(tab, false));
  });

  /** Ends the shell of the terminal pane (or it ended by itself) */
  function closeSide(tab: TabInfo) {
    tab.side = undefined;
    setTool(tab, 'terminal', false);
    void tick().then(() => {
      if (activeTabId === tab.id && document.activeElement === document.body) focusTabInput(tab.id);
    });
  }

  function closeTool(tab: TabInfo, id: ToolPaneId) {
    if (id === 'terminal') closeSide(tab);
    else {
      setTool(tab, id, false);
      focusTabInput(tab.id);
    }
  }

  /** Shows a file: in the preview pane, or in a window of its own when this one is too narrow for the pane */
  async function openFile(tab: TabInfo, base: string | null, path: string, where: 'auto' | 'pane' | 'window') {
    const wide = toolPaneWidths.previewMinWidth > 0 && windowWidth >= toolPaneWidths.previewMinWidth;
    if (where === 'window' || (where === 'auto' && !wide && tab.panes?.preview !== true)) {
      await invoke('open_preview_window', { target: tab.target, folder: base, path });
      return;
    }
    const preview = previews[tab.id];
    const file = { base, path };
    tab.file ??= file;
    if (!toolOpen(tab, 'preview')) setTool(tab, 'preview', true);
    if (tab.file.base === base && tab.file.path === path) preview?.refresh();
    else if (preview) preview.leave(() => (tab.file = file));
    else tab.file = file;
  }

  /** Types a path at the prompt of the terminal pane. Returns why it could not */
  async function typePath(tab: TabInfo, path: string): Promise<string | void> {
    const text = shellPath(path, tab.target === LOCAL_TARGET && /Win/.test(navigator.platform));
    if (text === null) return 'This path has control characters, so it is not typed into the terminal';
    const started = tab.side !== undefined;
    setTool(tab, 'terminal', true);
    // ssh may be asking for a password there
    if (!started && tab.target !== LOCAL_TARGET) return 'The terminal is connecting. Choose this again when its prompt is shown';
    await startSide(tab, true);
    await tick();
    const terminal = sideTerminals[tab.id];
    if (!terminal) return 'The terminal is starting. Choose this again when its prompt is shown';
    terminal.type(text);
  }

  /** In a project tab: goes on with a session of the other agent, in the place of this tab. Returns why it cannot */
  async function openOtherSession(from: TabInfo, session: RowSession, draft: () => string | null): Promise<string | void> {
    const { targets } = await invoke<{ targets: TargetInfo[] }>('get_targets');
    if (!tabs.some(({ id }) => id === from.id)) return;
    const target = targets.find(({ name }) => name === from.target);
    // This tab would be gone before the start fails
    if (!target?.agents.includes(session.agent) || !projectAvailable('chat', session.agent, target)) {
      return `${AGENT_LABELS[session.agent]} is not available on ${from.target}`;
    }
    const open = () => {
      const text = draft();
      if (text === null) return;
      const id = createChatTab(from.target, session.agent, from.id, text || undefined, undefined, session.sessionId, undefined, undefined, undefined, undefined, from.draftId, true);
      const info = tabs.find((t) => t.id === id);
      if (!info) return;
      info.askPermissions = from.askPermissions;
      info.panes = from.panes;
    };
    leavePreview(from, open);
  }

  // Runs then, unless the preview pane has unsaved edits and the user keeps them
  function leavePreview(tab: TabInfo, then: () => void) {
    const preview = previews[tab.id];
    if (!preview?.isDirty()) return then();
    activateTab(tab.id);
    setTool(tab, 'preview', true);
    preview.leave(then);
  }

  /** Calls move with how far the pointer has gone, until it is released. */
  function trackPointer(event: PointerEvent, move: (x: number, y: number, event: PointerEvent) => void, end: (cancelled: boolean) => void) {
    const handle = event.currentTarget as HTMLElement;
    if (!event.isPrimary) return;
    handle.setPointerCapture(event.pointerId);
    let moved = false;
    let ended = false;
    const stop = (cancelled: boolean) => {
      if (ended) return;
      ended = true;
      end(cancelled);
    };
    const onMove = (e: PointerEvent) => {
      if (ended || e.pointerId !== event.pointerId) return;
      moved = true;
      move(e.clientX - event.clientX, e.clientY - event.clientY, e);
    };
    const finish = (cancelled: boolean) => {
      handle.removeEventListener('pointermove', onMove);
      handle.removeEventListener('pointerup', onUp);
      handle.removeEventListener('pointercancel', onCancel);
      handle.removeEventListener('lostpointercapture', onCancel);
      window.removeEventListener('blur', onCancel);
      window.removeEventListener('keydown', onKey, true);
      if (handle.hasPointerCapture(event.pointerId)) handle.releasePointerCapture(event.pointerId);
      stop(cancelled);
    };
    const onUp = (e: PointerEvent) => {
      if (e.pointerId !== event.pointerId) return;
      // What is below the pointer can have changed since the last move
      if (moved) onMove(e);
      finish(false);
    };
    const onCancel = (e: Event) => {
      if (!('pointerId' in e) || e.pointerId === event.pointerId) finish(true);
    };
    // Esc must not stop the agent's reply meanwhile, nor after it cancelled the drag, until the release (it repeats while held)
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== 'Escape') return;
      e.preventDefault();
      e.stopPropagation();
      stop(true);
    };
    handle.addEventListener('pointermove', onMove);
    handle.addEventListener('pointerup', onUp);
    handle.addEventListener('pointercancel', onCancel);
    handle.addEventListener('lostpointercapture', onCancel);
    window.addEventListener('blur', onCancel);
    window.addEventListener('keydown', onKey, true);
  }

  function startPaneResize(event: PointerEvent, divider: Divider) {
    if (event.button !== 0) return;
    event.preventDefault();
    const before = paneLayout;
    const open = frontPanes;
    trackPointer(
      event,
      (x, y) => (paneLayout = resize(before, open, area.width, area.height, divider, divider.kind === 'column' ? x : y)),
      (cancelled) => {
        if (cancelled) paneLayout = before;
        else saveLayout();
      },
    );
  }

  const PANE_DRAG_THRESHOLD = 5;
  function startPaneDrag(event: PointerEvent, id: ToolPaneId) {
    let dragging = false;
    let target: ReturnType<typeof dropTarget> = null;
    trackPointer(
      event,
      (x, y, e) => {
        dragging ||= Math.hypot(x, y) >= PANE_DRAG_THRESHOLD;
        if (!dragging) return;
        const bounds = tabArea.getBoundingClientRect();
        target = dropTarget(paneLayout, frontArrangement.boxes, id, e.clientX - bounds.left, e.clientY - bounds.top);
        paneDrop = target?.box ?? null;
      },
      (cancelled) => {
        paneDrop = null;
        if (cancelled || !target) return;
        paneLayout = movePane(paneLayout, id, target.id, target.side);
        saveLayout();
      },
    );
  }

  // The height kept at the bottom of a terminal pane for the input area
  const TERMINAL_INPUT_HEIGHT = 100;

  /** The tab bar's group frame classes while split (group start / end, the visible group, a tab shown in a pane) */
  function tabGroupClasses(id: number): string {
    if (!split) return '';
    const group = tabGroups.find((g) => g.ids.includes(id));
    if (!group) return '';
    const classes = ['tab-grouped'];
    if (group.ids[0] === id) classes.push('tab-group-first');
    if (group.ids.at(-1) === id) classes.push('tab-group-last');
    if (group.key === visibleGroup) classes.push('tab-group-visible');
    // Do not override the text color (red) of a tab waiting for an answer
    if (id !== activeTabId && slotOfTab.has(id) && tabs.find((t) => t.id === id)?.agentState !== 'needs-answer') classes.push('tab-in-pane');
    return classes.join(' ');
  }

  /** The size and the border of a tab. A main tab and the dots of its sub-agents look like one tab, and share a row when the bar is on the left */
  function tabShapeClasses(id: number, dot: boolean): string {
    const part = tabParts.get(id);
    const border = tabsOnLeft ? 'h-8 border-b' : part === 'main' || part === 'child' ? '' : 'border-r';
    if (dot) return `${border} shrink-0 ${part === 'last' ? 'pe-1.5' : ''}`;
    // The × lies over a main tab with dots, so it must leave the number free
    if (part === 'main') return `${border} ${tabsOnLeft ? 'grow-[999] basis-24 min-w-0' : 'min-w-20 max-w-[200px]'}`;
    // Without a smallest width, the tabs beside many dots (which do not shrink) would be squeezed to nothing instead of the bar scrolling
    return `${border} ${tabsOnLeft ? 'w-full shrink-0' : 'min-w-14 max-w-[200px]'}`;
  }

  /** For a sub-agent away from its main tab: whose it is, since it is not a dot there */
  function detachedFrom(tab: TabInfo): string | undefined {
    const main = tabParts.get(tab.id) === 'detached' && tab.subagent ? mainTabOf(tab.subagent) : undefined;
    return main && `Sub-agent of "${shownTitle(main.id)}"`;
  }

  /** A pane's rect in px, within the chat box */
  function slotBox(slot: Slot, box: Box): Box {
    const rect = slotRect(slot, grid);
    return { left: box.left + (box.width * rect.left) / 100, top: box.top + (box.height * rect.top) / 100, width: (box.width * rect.width) / 100, height: (box.height * rect.height) / 100 };
  }

  const boxCss = ({ left, top, width, height }: Box) => `left: ${left}px; top: ${top}px; width: ${width}px; height: ${height}px;`;
  const slotCss = (slot: Slot) => boxCss(slotBox(slot, chatBox(activeTab)));

  /** The rect of a tab's contents. The overflow is not clipped (so the ⋮ menu and the like
   *  can extend outside the pane). Pressing a part that sticks out still goes to the pressed element's tab (paneOfEvent) */
  function paneRect(tab: TabInfo): string {
    const css = boxCss(slotBox(slotOfTab.get(tab.id) ?? slotAt(0, 0), chatBox(tab)));
    // While split, the focused pane's contents sit above the other panes and the empty panes (z-20), so that a ⋮ menu
    // or the like sticking out is not covered by panes later in the DOM. Below the pane frames (z-30)
    return split && tab.id === activeTabId ? `${css} z-index: 25;` : css;
  }

  /** Where the input area sits at the bottom of a terminal pane */
  // When the pane is lower than the input area, start at the pane's top (sticking out upward covers the summary bar or the row above).
  // With a single pane it sticks out downward as before splitting; while split it shrinks to the pane height (the row below would lose its clicks)
  function inputAreaRect(slot: Slot): string {
    const { left, top, width, height } = slotBox(slot, chatBox(activeTab));
    return boxCss({ left, top: Math.max(top, top + height - TERMINAL_INPUT_HEIGHT), width, height: split ? Math.min(TERMINAL_INPUT_HEIGHT, height) : TERMINAL_INPUT_HEIGHT });
  }

  // Terminal visibility and position: only terminals placed in a pane are shown, in the upper part of the pane.
  // Terminals not in a pane are hidden at the size of one pane (every pane has the same size, so bringing one to the front
  // does not change cols / rows; at 1 x 1 this is the full size, as before splitting)
  function placeTerminals() {
    for (const tab of tabs) {
      if (tab.kind !== 'terminal') continue;
      const terminal = terminalResources.get(tab.id)?.terminal;
      if (!terminal) continue;
      const slot = slotOfTab.get(tab.id);
      terminal.setActive(slot !== undefined);
      const { left, top, width, height } = slotBox(slot ?? slotAt(0, 0), chatBox(tab));
      terminal.place({ left: `${left}px`, top: `${top}px`, width: `${width}px`, height: `${Math.max(0, height - TERMINAL_INPUT_HEIGHT)}px` });
    }
  }
  $effect(placeTerminals);

  // While split, when the focus moves to another pane's element (by the Tab key, for example), focus that pane
  // (so keystrokes never reach a tab other than the outlined one). The shared input area is always in the focused pane.
  // The pane is decided by the tab whose contents contain the element (by position, elements sticking out of their pane are misjudged).
  // Moving to the pane makes activateTab focus the terminal input area, so give the focus back to the element the Tab key entered (xterm and the like)
  function onPaneFocusIn(event: FocusEvent) {
    const element = event.target;
    if (!split || !(element instanceof HTMLElement)) return;
    const id = tabOfNode(element);
    const slot = id === undefined ? undefined : slotOfTab.get(id);
    if (slot === undefined || slot === focusedSlot) return;
    focusPane(slot);
    if (document.activeElement !== element && element.isConnected) element.focus({ preventScroll: true });
  }

  /** The pane of the tab containing node (including a terminal's empty input area) */
  function paneOfNode(node: Element | null): Slot | undefined {
    if (!node) return undefined;
    const placeholder = node.closest<HTMLElement>('[data-input-area-of]');
    const id = placeholder ? Number(placeholder.dataset.inputAreaOf) : tabOfNode(node);
    return id === undefined ? undefined : slotOfTab.get(id);
  }

  /** The tab whose contents (chat tab, new tab screen, terminal) contain node. undefined for the shared input area and empty panes */
  function tabOfNode(node: Node): number | undefined {
    for (const tab of tabs) {
      if (tab.kind === 'chat' && chatTabs[tab.id]?.containsNode(node)) return tab.id;
      if (tab.kind === 'launcher' && newTabs[tab.id]?.containsNode(node)) return tab.id;
      if (tab.kind === 'terminal' && terminalResources.get(tab.id)?.terminal.element.contains(node)) return tab.id;
    }
    return undefined;
  }

  // When a tab lands in the focused pane while no tab is in front (a drag or a grid shape change put a tab where an empty pane
  // had the focus), bring that tab to the front, so the frame and the front tab never disagree
  $effect(() => {
    if (activeTabId !== null || !emptyPane) return;
    const id = paneSlots.get(focusedSlot);
    if (id !== undefined) untrack(() => activateTabQuietly(id));
  });

  // While split, focus the pressed pane. While xterm reports the mouse to the app, the textarea may not take the focus,
  // so this listens to pointerdown rather than focusin
  function onPanePointerDown(event: PointerEvent) {
    if (!split || event.button !== 0) return;
    // Switch right on the press (waiting for the release would let keystrokes typed into the pressed pane's input meanwhile reach a pane without the frame)
    const slot = paneOfEvent(event.target instanceof Element ? event.target : null, event.clientX, event.clientY);
    if (slot !== null && slot !== focusedSlot) focusPane(slot);
  }

  // The pane of an element (and a position): the focused pane for the shared input area, otherwise the pane of the tab containing the element, otherwise by position
  // (so pressing or dropping on an element sticking out of its pane, or on an input area overlapping the row above in a low pane, goes to the visible element's tab)
  function paneOfEvent(element: Element | null, x: number, y: number): Slot | null {
    // Outside the tab content column (ACE's completion popup under the body, for example), the shared input area and the like are the focused pane
    if (element && (!mainElement.contains(element) || editorElement.contains(element))) return focusedSlot;
    return paneOfNode(element) ?? slotAtClientPoint(x, y);
  }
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

  // A replacement (Open on the new tab screen, Move…) keeps the position and the group. A new tab joins the end of the visible group
  // if it has room, otherwise starts a new group at the right end
  // mainId: the ID of the main tab of a sub-agent, which opens in its family without coming to the front
  function addTab(tab: TabInfo, replaceId?: number, mainId?: number) {
    if (tab.kind !== 'launcher') void loadAvatar(tab.target);
    const index = replaceId === undefined ? -1 : tabs.findIndex((t) => t.id === replaceId);
    if (index === -1) {
      const entries = mainId === undefined ? addToGroups(familyEntries, tab.id, visibleGroup, paneCapacity) : addToFamily(familyEntries, tab.id, mainId, paneCapacity);
      const at = entries.findIndex((entry) => entry.id === tab.id);
      tab.group = entries[at].group;
      tabs.splice(at, 0, tab);
    } else {
      tab.group = tabs[index].group;
      tabs.splice(index, 1, tab);
    }
    if (replaceId !== undefined) summarizer?.untrack(replaceId);
    if (replaceId !== undefined) toolContexts = { ...toolContexts, [replaceId]: undefined };
    if (mainId === undefined) activateTab(tab.id);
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
      return createChatTab(spec.target, agent, replaceId, message, cwd, undefined, undefined, undefined, spec.persistent, undefined, undefined, spec.project);
    }
    return createTerminalTab(spec.target, spec.agent, replaceId, message, cwd);
  }

  function createChatTab(target: string, agent: ChatAgent, replaceId?: number, presetMessage?: string, cwd?: string, resume?: string, notes?: TransferNote[], model?: string, persistent?: boolean, attach?: string, draftId: string = newDraftId(), project?: boolean): number | undefined {
    if (!ready) return;
    const id = nextTabId++;
    addTab({ id, title: target === LOCAL_TARGET ? `Chat ${id}` : target, kind: 'chat', target, agent, presetMessage, cwd, resume, attach, notes, model, persistent, draftId, project }, replaceId);
    trackChatTab(id);
    return id;
  }

  function trackChatTab(id: number) {
    summarizer?.track(id, () => chatTabs[id]?.summaryText() ?? '', () => !(chatTabs[id]?.isBusy() ?? false), () => chatTabs[id]?.sessionKey() ?? null);
  }

  // ---- Sub-agents of project tabs (projects/subagents.ts) ----
  let approvals = $state.raw<PendingApproval[]>([]);
  const subagents = new SubagentManager({
    invoke,
    showApprovals: (next) => (approvals = next),
    keepUnsaved: (reports) => keepUnsavedReports(reports),
    tabs: () => tabs.flatMap((t) => (t.kind === 'chat' && t.subagent ? [{ tabId: t.id, agent: t.agent, info: t.subagent, state: t.agentState }] : [])),
    // The user goes on in the tab they are in, so it opens behind
    open(agent, info, prompt) {
      const id = nextTabId++;
      const main = mainTabOf(info);
      addTab({ id, title: info.title, userTitle: normalizeUserTitle(info.title), kind: 'chat', target: info.target, agent, cwd: info.cwd, submitMessage: prompt, draftId: newDraftId(), askPermissions: main?.askPermissions, subagent: info }, undefined, main?.id ?? -1);
      trackChatTab(id);
    },
    chat: chatHandle,
    mainChat: (parent) => chatHandle(mainTabId(parent)),
    asksPermissions: (parent) => tabs.find((t) => t.id === mainTabId(parent))?.askPermissions ?? false,
    mainSession: (parent) => chatTabs[mainTabId(parent)]?.sessionKey() ?? null,
  });

  // Reports that could not be written to a target. In localStorage, so that they outlive the app
  const unsavedKey = () => `${draftKey}:unsaved-reports`;
  function keepUnsavedReports(reports: UnsavedReport[]) {
    try {
      if (reports.length === 0) draftStorage()?.removeItem(unsavedKey());
      else draftStorage()?.setItem(unsavedKey(), JSON.stringify(reports));
    } catch (e) {
      console.warn('unsaved reports:', e);
    }
  }
  const RETRY_REPORTS_MS = 60_000;

  const mainTabId = (parent: string) => tabs.find((t) => t.project && t.draftId === parent)?.id ?? -1;

  function chatHandle(id: number) {
    const chat = chatTabs[id];
    return chat && { enqueue: chat.enqueue, stopTurn: chat.stopTurn, recentText: chat.summaryText };
  }

  function mainTabOf(info: SubagentInfo): TabInfo | undefined {
    return tabs.find((t) => t.project && t.draftId === info.parent);
  }

  function tabLink(tab: TabInfo): SubagentLink {
    return { tabId: tab.id, title: shownTitle(tab.id), agent: tab.agent, state: tab.agentState };
  }

  function mainLink(tab: TabInfo): SubagentLink | undefined {
    const main = tab.subagent && mainTabOf(tab.subagent);
    return main && tabLink(main);
  }

  // When Move… moves a session to another target, it is a continuation of the same conversation, so the user's name and summary are carried over
  function moveChatTab(from: TabInfo, move: { target: string; cwd: string; resume: string; notes: TransferNote[]; message: string; model: string }) {
    const { userTitle, userSummary } = from;
    const id = createChatTab(move.target, 'claude', from.id, move.message, move.cwd || undefined, move.resume, move.notes, move.model);
    const info = tabs.find((t) => t.id === id);
    if (info && userTitle) info.userTitle = userTitle;
    if (info && userSummary) info.userSummary = userSummary;
    if (info && from.askPermissions) info.askPermissions = true;
    if (info) info.panes = from.panes;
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
    // Size it to the pane without waiting for the $effect. When tabs are opened in a row (reopening, for example), the next tab comes to the front before the effect,
    // and this one would be fitted at the full size without ever being placed, changing cols / rows the first time it comes to the front
    placeTerminals();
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

  function openCliRequest(request: CliTabRequest) {
    const message = request.message ?? undefined;
    const draft = request.submit ? undefined : message;
    const cwd = request.cwd ?? undefined;
    // Rust lets --resume through only for chat tabs
    const id = request.resume && isChatAgent(request.agent)
      ? createChatTab(request.target, request.agent, undefined, draft, cwd, request.resume)
      : openTab(request, undefined, draft, cwd);
    const info = tabs.find((t) => t.id === id);
    if (!info) return;
    if (request.submit) info.submitMessage = message;
    if (request.ask_permissions) info.askPermissions = true;
    if (request.from_top) info.fromTop = true;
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
  // A dot has it also in front: its name is nowhere else in the tab bar.
  // Not shown while the name input box is shown either
  let hoveredTab = $state<{ id: number; element: HTMLElement } | null>(null);
  // No tooltip while a tab is being dragged (other tabs can get mouseenter even during capture)
  let tabDragging = $state(false);
  const tooltipTab = $derived(
    hoveredTab && !tabDragging && (hoveredTab.id !== activeTabId || isDot(hoveredTab.id)) && hoveredTab.id !== renamingTabId
      ? tabs.find((t) => t.id === hoveredTab!.id)
      : undefined,
  );
  // When other tabs' names or the front tab change, tab widths change and the position the tooltip points at shifts, so use this as a trigger to reposition
  const tabBarLayoutKey = $derived(
    [tabSide, activeTabId, ...tabs.map((t) => `${t.id}:${tabNameOverride(t.userTitle, t.autoTitle) ?? t.title}:${t.agentState ?? ''}`)].join('\u0000'),
  );
  function withMain(tab: TabInfo, text: string): string {
    const from = detachedFrom(tab);
    return from ? `${text}\n${from}` : text;
  }
  /** The tab description (the front tab's title attribute). The user's name goes first so it can be read even when truncated */
  function tabHoverText(tab: TabInfo, hasAvatar: boolean): string {
    const hover = tabHoverTitle(tab.title, tab.target, hasAvatar);
    return withMain(tab, tabTitle(tab.userTitle ? `${tab.userTitle}\n${hover}` : hover, tab.agentState === 'needs-answer'));
  }
  /**
   * The tooltip heading. The name shown in the tab bar (the user's name or the LLM's name) first, and the original title (with the target) on the next line.
   * Unlike the title attribute (tabHoverText), the LLM's name is also put first because the main use on background tabs is reading truncated names
   */
  function tabTooltipTitle(tab: TabInfo, hasAvatar: boolean): string {
    const hover = tabHoverTitle(tab.title, tab.target, hasAvatar);
    const name = tabNameOverride(tab.userTitle, tab.autoTitle);
    return withMain(tab, tabTitle(name && name !== hover ? `${name}\n${hover}` : hover, tab.agentState === 'needs-answer'));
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
    if (lost && !closeConfirm && !showSettings && !showAbout && !showLicenses) focusFocusedPane();
  }

  // Moves the DOM focus to the focused pane (the front tab's input, or the pane element if it is empty)
  function focusFocusedPane() {
    if (activeTabId !== null) focusTabInput(activeTabId);
    else if (emptyPane) document.querySelector<HTMLElement>(`[data-empty-pane="${focusedSlot}"]`)?.focus();
  }

  // Switches the front tab without a user action (when the pane count or shape changes, for example). If Settings or another dialog is shown,
  // the input behind must not take its focus (ChatTab focuses on the next flush after coming to the front, so give it back after that)
  function activateTabQuietly(id: number) {
    const modal = showSettings || showAbout || showLicenses || closeConfirm !== null;
    const focused = document.activeElement;
    activateTab(id);
    if (!modal || !(focused instanceof HTMLElement)) return;
    focused.focus({ preventScroll: true });
    void tick().then(() => {
      if (focused.isConnected) focused.focus({ preventScroll: true });
    });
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
    if (!tab || tab.agentState === state) return;
    // The process ended, or it could not start. If a turn was going, ChatTab tells its end; an instruction that was never sent has no turn
    const ended = tab.agentState !== undefined && tab.agentState !== 'stopped' && state === 'stopped';
    tab.agentState = state;
    // The target can be reached again
    if (state === 'needs-prompt' && (tab.project || tab.subagent)) void subagents.retryUnsaved();
    if (ended && tab.subagent?.running) {
      void tick().then(() => subagents.turnEnded(id, { outcome: 'failed', text: 'The agent is not running. The reason is shown in its tab.', sessionId: null, backgroundTasks: 0 }));
    }
  }

  // ---- OS notifications of chat tabs (chat/attention.ts, notify.rs) ----
  // The `notifications` setting: which of the two to show
  type NotificationSettings = Record<Attention, boolean>;
  const DEFAULT_NOTIFICATIONS: NotificationSettings = { finished: true, waiting: true };
  let notificationSettings: NotificationSettings = DEFAULT_NOTIFICATIONS;

  // Shows a notification unless the user can see the tab: the window is in front and the tab is in a pane
  async function notifyAttention(id: number, attention: Attention) {
    if (!notificationSettings[attention]) return;
    // Take the name and the pane at the moment it happened (the tab can be switched or closed while asking for the focus)
    const tabName = shownTitle(id);
    if (slotOfTab.has(id) && (await getCurrentWindow().isFocused().catch(() => document.hasFocus()))) return;
    if (!tabs.some((t) => t.id === id)) return;
    invoke('notify_agent', { tabId: id, tabName, attention }).catch((e) => console.warn('notification:', e));
  }

  // Schedule a save when the tab order, the front tab, or the items used for reopening change (things like the waiting-for-answer mark are not saved)
  $effect(() => {
    void tabs.map((t) => [t.id, t.kind, t.target, t.cwd, t.autoTitle, t.userTitle, t.summary, t.userSummary, t.side?.cwd, t.panes, t.subagent?.running, t.subagent?.parent]);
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
    // One that was never shown since the tab was reopened is kept too
    const side: SavedSide | undefined = tab.side ? { cwd: tab.side.cwd } : tab.sideCwd !== undefined ? { cwd: tab.sideCwd } : undefined;
    // The file in the preview pane is not reopened, so neither is the pane
    const { preview: _, ...panes } = tab.panes ?? {};
    if (tab.kind === 'launcher') return { kind: 'launcher' };
    if (tab.kind === 'terminal') {
      // For local, the shell's current directory (where it cd'd to). When it cannot be read, and for remote, what was given when opening
      const current = tab.target === LOCAL_TARGET ? await invoke<string | null>('shell_cwd', { id: tab.id }).catch(() => null) : null;
      const draft = terminalResources.get(tab.id)?.editorSession.getValue() || undefined;
      return { kind: 'terminal', target: tab.target, agent: tab.terminalAgent ?? 'shell', cwd: current ?? tab.cwd, draft, autoTitle: tab.autoTitle, userTitle: tab.userTitle, summary: tab.summary, userSummary: tab.userSummary, side, panes };
    }
    const snapshot = chatTabs[tab.id]?.snapshot();
    return {
      kind: 'chat',
      target: tab.target,
      agent: tab.agent,
      cwd: snapshot ? snapshot.cwd || undefined : tab.cwd,
      resume: snapshot ? snapshot.resume ?? undefined : tab.resume,
      persistent: tab.persistent || undefined,
      askPermissions: tab.askPermissions || undefined,
      project: tab.project || undefined,
      subagent: tab.subagent ? { ...tab.subagent } : undefined,
      attach: snapshot ? snapshot.attach ?? undefined : tab.attach,
      model: snapshot ? snapshot.model || undefined : tab.model,
      draft: snapshot ? snapshot.draft || undefined : tab.presetMessage,
      draftId: tab.draftId,
      autoTitle: tab.autoTitle,
      userTitle: tab.userTitle,
      summary: tab.summary,
      userSummary: tab.userSummary,
      side,
      panes,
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
  async function restoreTabs(saved: SavedTab[], active: number | null) {
    restoring = true;
    try {
      const ordered = gatherFamilies(saved, (tab) => {
        const parent = tab.kind === 'chat' ? tab.subagent?.parent : undefined;
        return parent === undefined ? undefined : saved.find((t) => t.kind === 'chat' && t.project && t.draftId === parent);
      });
      const opened = ordered.map((tab) => {
        if (tab.kind === 'launcher') return createLauncherTab();
        const id = tab.kind === 'terminal'
          ? createTerminalTab(tab.target, tab.agent, undefined, tab.draft, tab.cwd)
          : createChatTab(tab.target, tab.agent, undefined, tab.draft, tab.cwd, tab.resume, undefined, tab.model, tab.persistent, tab.attach, tab.draftId, tab.project);
        const info = tabs.find((t) => t.id === id);
        if (info) {
          info.autoTitle = tab.autoTitle;
          info.userTitle = tab.userTitle;
          info.summary = tab.summary;
          info.userSummary = tab.userSummary;
          info.panes = tab.panes;
          info.sideCwd = tab.side?.cwd;
          if (tab.kind === 'chat') {
            info.askPermissions = tab.askPermissions;
            info.subagent = tab.subagent;
          }
        }
        return id;
      });
      const activeId = active === null ? undefined : opened[ordered.indexOf(saved[active])];
      if (activeId !== undefined) activateTab(activeId);
      await tick();
      subagents.tellInterrupted();
    } finally {
      restoring = false;
    }
    saver.schedule();
  }

  function activateTab(id: number | null) {
    // When moving to another tab (Cmd+1–9, Cmd+Shift+] and so on), confirm the name edit. So that the focus taken by the new tab's input box
    // is not taken as the app moving it on its own and sent back to the name input box
    if (renamingTabId !== null && renamingTabId !== id) finishRenameTab(true);
    activeTabId = id;
    if (id !== null) emptyPane = null;

    // The terminals' visibility and position are decided by the $effect that watches the pane assignment.
    // A chat tab has its own input box and focuses it itself when it comes to the front
    const next = id === null ? undefined : terminalResources.get(id);
    if (next) {
      editor.setSession(next.editorSession);
      editor.focus();
    } else {
      editor.setSession(idleEditorSession);
    }
  }

  // Focuses a pane (on a press, Cmd+Option+arrows, a file drop). An empty pane gets the focus on the pane element itself
  // (if it stayed in the previous tab's input, keystrokes would reach a tab other than the outlined one)
  function focusPane(slot: Slot) {
    const id = paneSlots.get(slot);
    if (id !== undefined) {
      if (id !== activeTabId) activateTab(id);
      return;
    }
    if (visibleGroup === null) return;
    const group = visibleGroup;
    activateTab(null);
    emptyPane = { group, slot };
    void tick().then(() => document.querySelector<HTMLElement>(`[data-empty-pane="${slot}"]`)?.focus());
  }

  // Pressing an empty pane: add a new tab screen to the visible group (it goes into the next pane from the top left)
  function openInEmptyPane() {
    createLauncherTab();
  }

  // Applies the split panes, notifications and tab bar position saved in Settings without a restart. Reloading runs config_override_command,
  // so only when they changed
  async function reloadSettings(keys: string[]) {
    if (!keys.some((key) => key.startsWith('panes.') || key.startsWith('toolPanes.') || key.startsWith('notifications.') || key === 'tabPosition')) return;
    const settings = await invoke<{ panes?: PaneBreakpoints; toolPanes?: ToolPaneWidths; notifications?: NotificationSettings; tabPosition?: TabPosition }>('get_startup_settings').catch(() => null);
    if (!settings || destroyed) return;
    notificationSettings = settings.notifications ?? DEFAULT_NOTIFICATIONS;
    tabPosition = settings.tabPosition ?? DEFAULT_TAB_POSITION;
    paneBreakpoints = settings.panes ?? DEFAULT_PANE_BREAKPOINTS;
    toolPaneWidths = settings.toolPanes ?? DEFAULT_TOOL_PANE_WIDTHS;
    relayoutPanes();
  }

  function movePaneFocus(direction: Direction) {
    const next = neighbor(focusedSlot, grid, direction);
    if (next !== null) focusPane(next);
  }

  // The pane under a point on the screen (CSS px). null outside the chat pane
  function slotAtClientPoint(x: number, y: number): Slot | null {
    const bounds = mainElement.getBoundingClientRect();
    const box = chatBox(activeTab);
    const [across, down] = [(x - bounds.left - box.left) / box.width, (y - bounds.top - box.top) / box.height];
    if (!(across >= 0 && across < 1 && down >= 0 && down < 1)) return null;
    return slotAtPoint(across, down, grid);
  }

  // When the tab area size changes. If the pane count changes, the groups are rebuilt in tab bar order
  // (the focused tab stays; the visible group becomes that tab's group).
  // The size includes the tool panes: which of them are open depends on the front tab, so without them moving the focus across panes
  // would change the pane count and the groups every time
  function relayoutPanes() {
    const width = tabArea.clientWidth;
    const height = tabArea.clientHeight;
    // Do not recompute while hidden (size 0); it would regroup all the tabs
    if (width === 0 || height === 0) return;
    if (width !== area.width || height !== area.height) area = { width, height };
    const next = gridFor(width, height, paneBreakpoints);
    if (next.cols === grid.cols && next.rows === grid.rows) return;
    const capacityChanged = capacityOf(next) !== paneCapacity;
    // While an empty pane has the focus, its group's first tab is the anchor
    const anchor = activeTabId === null ? tabGroups.find((g) => g.key === visibleGroup)?.ids[0] : undefined;
    grid = next;
    if (capacityChanged) {
      // Bring back the sub-agents that the previous groups kept away from their main tab
      const gathered = gatherFamilies(tabs, (t) => t.subagent && mainTabOf(t.subagent));
      if (gathered.some((tab, index) => tab.id !== tabs[index].id)) {
        // WebKit takes the focus from a moved name input without a blur
        const renaming = renamingTabId !== null;
        finishRenameTab(true);
        tabs = gathered;
        if (renaming) focusFocusedPane();
      }
      const entries = regroup(tabs.map((t) => t.id), paneCapacity);
      tabs.forEach((tab, index) => (tab.group = entries[index].group));
      if (activeTabId === null && tabs.length > 0) activateTabQuietly(anchor ?? tabs[0].id);
      return;
    }
    // When only the shape changes, the empty pane's focus is clamped to the grid edge; if a tab is there, bring it to the front
    if (activeTabId === null && emptyPane) {
      const slot = clampToGrid(emptyPane.slot, grid);
      const id = paneSlots.get(slot);
      if (id !== undefined) activateTabQuietly(id);
      else if (slot !== emptyPane.slot) {
        // The old empty pane element is removed and the focus falls to the body, so move it to the new element
        emptyPane = { group: emptyPane.group, slot };
        void tick().then(() => {
          // Do not take it from Settings or another dialog
          if (document.activeElement === null || document.activeElement === document.body) document.querySelector<HTMLElement>(`[data-empty-pane="${slot}"]`)?.focus();
        });
      }
    }
  }

  // The close-tab action (Cmd+W, the tab's ×). If the chat tab's input box has unsent text, ask before closing
  function requestCloseTab(id: number) {
    // If a name is being edited, confirm it first (finish before the close confirmation takes the focus)
    finishRenameTab(true);
    const tab = tabs.find((t) => t.id === id);
    if (!tab) return;
    if (previews[id]?.isDirty()) {
      leavePreview(tab, () => requestCloseTab(id));
      return;
    }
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
    void subagents.tabClosed(id);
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
    const closedDraftId = tabs[index].project ? tabs[index].draftId : undefined;
    if (closedDraftId) subagents.mainClosed(closedDraftId);
    const closedGroup = tabs[index].group ?? 0;
    const closedGroupIndex = tabGroups.findIndex((g) => g.key === closedGroup);
    const closedPosition = tabGroups[closedGroupIndex]?.ids.indexOf(id) ?? 0;

    tabs.splice(index, 1);
    summarizer?.untrack(id);
    toolContexts = { ...toolContexts, [id]: undefined };
    const resources = terminalResources.get(id);
    terminalResources.delete(id);
    delete chatTabs[id];
    delete newTabs[id];

    if (activeTabId === id || (activeTabId === null && emptyPane && !tabs.some((t) => t.group === emptyPane!.group))) {
      activateTab(neighborAfterClose(id, closedGroup, closedGroupIndex, closedPosition));
    }

    resources?.terminal.dispose();
    resources?.editorSession.destroy();
    syncOpenDrafts();
  }

  // The tab to bring to the front instead of a closed one: preferably from the rest of the same group (the same position after shifting, or the last),
  // and if the group became empty, the tab at the same position in the neighboring group (right, otherwise left)
  function neighborAfterClose(closedId: number, group: number, groupIndex: number, position: number): number | null {
    const groups = groupsOf(tabs.filter((t) => t.id !== closedId).map((t) => ({ id: t.id, group: t.group ?? 0 })));
    const same = groups.find((g) => g.key === group);
    const next = same ?? groups[Math.min(groupIndex, groups.length - 1)];
    if (!next) return null;
    return next.ids[Math.min(position, next.ids.length - 1)];
  }

  // Dragging in the tab bar. The place comes from dropPlace, and a main tab takes its sub-agents along. A tab can move into another group, and an overflow starts a new group to its right. The visible group
  // is the focused tab's group (if that tab moves to another group, that group is shown).
  // Reorders do not happen in rapid succession, so save right away without throttling
  function reorderTab(sourceId: number, targetId: number, before: boolean) {
    const moved = moveFamily(familyEntries, sourceId, { id: targetId, before }, paneCapacity);
    if (!moved) return;
    const besideEmptyPane = activeTabId === null && emptyPane ? tabs.find((t) => t.group === emptyPane!.group)?.id : undefined;
    const byId = new Map(tabs.map((t) => [t.id, t]));
    tabs = moved.map((entry) => {
      const tab = byId.get(entry.id)!;
      tab.group = entry.group;
      return tab;
    });
    // If the last tab of the group whose empty pane had the focus moved, follow that tab (the group is gone).
    // It is not always the dragged one: a main tab takes its sub-agents along
    if (besideEmptyPane !== undefined && !tabs.some((t) => t.group === emptyPane?.group)) activateTab(besideEmptyPane);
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
      case 'toggle_terminal':
        // Behind a dialog the pane would take the focus from it
        if (showSettings || showAbout || showLicenses || closeConfirm) break;
        if (activeTab && toolsOf(activeTab).includes('terminal')) toggleTool('terminal');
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
        // Do nothing while an empty pane has the focus (activeTabId is null, but there are tabs)
        if (activeTabId !== null) requestCloseTab(activeTabId);
        else if (tabs.length === 0) invoke('hide_app');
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

  const ARROW_DIRECTIONS: Record<string, Direction | undefined> = { ArrowLeft: 'left', ArrowRight: 'right', ArrowUp: 'up', ArrowDown: 'down' };

  // Cmd+1–8 for the Nth numbered tab, Cmd+9 for the last one (same as browsers)
  // Registered as capture so it is caught before reaching xterm or ACE
  function handleTabShortcut(event: KeyboardEvent) {
    // Moving between panes (Cmd+Option+arrows, Alt+arrows on Windows). Taken only while split (with a single pane, they go to ACE's
    // "add a cursor above / below" and to the shell)
    const paneKey = isMac ? event.metaKey && event.altKey && !event.ctrlKey : event.altKey && !event.metaKey && !event.ctrlKey;
    const direction = ARROW_DIRECTIONS[event.key];
    if (split && paneKey && !event.shiftKey && direction && !showSettings && !showAbout && !showLicenses && !closeConfirm) {
      event.preventDefault();
      event.stopPropagation();
      movePaneFocus(direction);
      return;
    }
    // The menu item shows and hides the terminal pane. ACE and CodeMirror have bindings for the same keys, and a key the page has handled
    // does not reach the menu, so it is kept from them. A held key must not toggle again and again, so its repeats do not reach the menu
    const terminalKey = isMac
      ? event.metaKey && !event.ctrlKey && !event.shiftKey
      : event.ctrlKey && !event.metaKey && event.shiftKey;
    if (terminalKey && !event.altKey && event.key.toLowerCase() === 'd') {
      event.stopPropagation();
      if (event.repeat) event.preventDefault();
      return;
    }
    if (!(event.metaKey || event.ctrlKey) || event.shiftKey || event.altKey) return;
    if (!/^[1-9]$/.test(event.key)) return;

    const n = Number(event.key);
    const tab = n === 9 ? numberedTabs[numberedTabs.length - 1] : numberedTabs[n - 1];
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
      fontSize: `${TERMINAL_FONT_SIZE}px`,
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
    // A notification of a chat tab was clicked (Rust has brought the window to the front)
    await subscribe(
      listen<number>('notification_clicked', (event) => {
        if (tabs.some((t) => t.id === event.payload)) activateTab(event.payload);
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
    const settings = await invoke<{ tab: TabSpec | null; restoreTabs: boolean; panes?: PaneBreakpoints; toolPanes?: ToolPaneWidths; notifications?: NotificationSettings; tabPosition?: TabPosition }>('get_startup_settings').catch(() => ({ tab: null, restoreTabs: true, panes: undefined, toolPanes: undefined, notifications: undefined, tabPosition: undefined }));
    restoreEnabled = settings.restoreTabs;
    tabPosition = settings.tabPosition ?? DEFAULT_TAB_POSITION;
    notificationSettings = settings.notifications ?? DEFAULT_NOTIFICATIONS;
    paneBreakpoints = settings.panes ?? DEFAULT_PANE_BREAKPOINTS;
    toolPaneWidths = settings.toolPanes ?? DEFAULT_TOOL_PANE_WIDTHS;
    relayoutPanes();
    const paneObserver = new ResizeObserver(() => relayoutPanes());
    paneObserver.observe(tabArea);
    unlisteners.push(() => paneObserver.disconnect());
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
    subagents.restoreUnsaved(parseUnsaved(draftStorage()?.getItem(unsavedKey()) ?? null));
    const retryReports = setInterval(() => void subagents.retryUnsaved(), RETRY_REPORTS_MS);
    unlisteners.push(() => clearInterval(retryReports));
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
        // Focus the pane at the drop position before inserting (so nothing goes to another pane's target). The pane is decided by the tab
        // containing the element there (a drop on an element sticking out of its pane goes to the visible element's tab). The focus does not
        // move during the drag (over): changing the front tab can open and close tool panes, moving the pane borders away from the drop.
        // Tauri types the position as PhysicalPosition, but on macOS wry passes points unscaled. Only Windows (WebView2) divides
        if (event.payload.type === 'drop' && split) {
          const scale = isMac ? 1 : window.devicePixelRatio || 1;
          const x = event.payload.position.x / scale;
          const y = event.payload.position.y / scale;
          const slot = paneOfEvent(document.elementFromPoint(x, y), x, y);
          if (slot !== null && slot !== focusedSlot) focusPane(slot);
        }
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

<!-- The tooltip is for reading tabs. Hide it when a key is typed, the tab bar scrolls, or the window loses focus
     (scrolling shifts the tab positions and the tooltip would point at nothing. scroll does not bubble, so it is caught with capture on document) -->
<svelte:window bind:innerWidth={windowWidth} onblur={hideTabTooltip} onresize={hideTabTooltip} onkeydowncapture={hideTabTooltip} />
<svelte:document onscrollcapture={hideTabTooltip} />

<svelte:head>
  <link
    rel="stylesheet"
    href="https://cdn.jsdelivr.net/npm/@xterm/xterm@5.5.0/css/xterm.css"
  />
</svelte:head>

<!-- The number sits on the dot that shows the state of the chat tab's agent. Tabs without a number show only the dot -->
{#snippet tabIndicator(tab: TabInfo)}
  {@const index = numberedTabs.indexOf(tab)}
  {@const state = indicatorState(tab.agentState, tasksOf(tab).length)}
  {#if index >= 0 && index < 9}
    <span
      class="shrink-0 {tabNumberClasses(state, isHighlighted(tab.id))}"
      aria-label={tabIndicatorLabel(state) ? `Tab ${index + 1}, ${tabIndicatorLabel(state)}` : undefined}
    >{index + 1}</span>
  {:else if tabDotClasses(state)}
    <span class="shrink-0 {tabDotClasses(state)}" aria-label={tabIndicatorLabel(state)}></span>
  {/if}
{/snippet}

<div class="flex h-screen w-screen {tabsOnLeft ? '' : 'flex-col'}">
  <div
    class="flex shrink-0 bg-[#141414] border-[#333] text-xs select-none {tabsOnLeft ? 'flex-col border-r' : 'items-stretch h-8 border-b'}"
    style:width={tabsOnLeft ? `${LEFT_TAB_BAR_WIDTH}px` : undefined}
  >
    <div class="flex {tabsOnLeft ? 'tab-bar-left flex-wrap content-start min-h-0 overflow-x-hidden overflow-y-auto' : 'flex-1 min-w-0 overflow-x-auto'}" data-annotate="tab-bar" bind:this={tabBarElement} use:tabDrag={{ vertical: tabsOnLeft, movesWith: (id) => draggedTabs(familyEntries, id), placeFor: (source, target, before) => dropPlace(familyEntries, source, target, before), onMove: reorderTab, onStart: startTabDrag, onEnd: endTabDrag }}>
      <!-- Tabs stay in a single keyed each (wrapping them in per-group elements would recreate the tab elements on a regroup:
           a name being edited loses its selection, and Chromium sends a mouseenter to the tab under the pointer).
           The group frames while split (tabGroupClasses) and the shape of main tabs and sub-agents (tabShapeClasses) come from per-tab classes -->
      {#each tabs as tab (tab.id)}
        {@const avatar = avatarOf(tab)}
        {@const dot = isDot(tab.id) && renamingTabId !== tab.id}
        {@const hasDots = tabParts.get(tab.id) === 'main'}
        {@const overlayClose = hasDots && renamingTabId !== tab.id}
        {#if tabsOnLeft && hasDots}
          <!-- Starts a new row, also when the dots of the tab before have left room in theirs -->
          <div class="w-full" aria-hidden="true"></div>
        {/if}
        <!-- The pointer entering and leaving is only for showing the tooltip (TabTooltip); the buttons inside handle the actions -->
        <!-- svelte-ignore a11y_no_static_element_interactions -->
        <div
          class="group relative touch-none flex items-center border-[#333] cursor-default {tabShapeClasses(tab.id, dot)} {tabClasses(tab.id === activeTabId, tab.agentState === 'needs-answer' && !dot, isHighlighted(tab.id))} {tabGroupClasses(tab.id)}"
          data-tab-id={tab.id}
          data-tab-inline={dot ? tabParts.get(tab.id) : undefined}
          data-tab-dots={hasDots ? '' : undefined}
          style={isHighlighted(tab.id) ? `background-color: ${ACTIVE_TAB_BG_COLOR};` : ''}
          title={tab.id === activeTabId && !dot ? tabSummaryTitle(tabHoverText(tab, avatar !== undefined), summaryBarShown ? undefined : tabSummaryOverride(tab.userSummary, tab.summary)) : undefined}
          onmouseenter={(event) => (hoveredTab = { id: tab.id, element: event.currentTarget })}
          onmouseleave={() => {
            if (hoveredTab?.id === tab.id) hoveredTab = null;
          }}
          onmousedown={() => (hoveredTab = null)}
        >
          {#if dot}
            {@const state = indicatorState(tab.agentState, tasksOf(tab).length)}
            <button
              type="button"
              class="flex items-center justify-center w-[17px] h-full"
              aria-label="Sub-agent {shownTitle(tab.id)}, {tabIndicatorLabel(state) ?? 'not running'}"
              aria-current={tab.id === activeTabId ? 'true' : undefined}
              data-annotate="subagent-dot"
              onclick={() => activateTab(tab.id)}
              ondblclick={() => startRenameTab(tab.id)}
            >
              <span class={subagentDotClasses(state, tab.id === activeTabId ? 'front' : slotOfTab.has(tab.id) ? 'pane' : 'behind')} aria-hidden="true">{tab.agentState === 'needs-answer' ? WAITING_BADGE : ''}</span>
            </button>
          {:else if renamingTabId === tab.id}
            <!-- The tab name input box (CYBERNEURA-DEV-1512). Keys are stopped here and not passed to the tab or input box shortcuts
                 (Cmd+1–9 are caught by the window capture, so they still work while editing) -->
            <span class="shrink-0 flex items-center ps-3">{@render tabIndicator(tab)}</span>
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
            class="flex items-center gap-1.5 min-w-0 h-full ps-3 pe-1 {tabsOnLeft ? 'flex-1' : ''}"
            onclick={() => activateTab(tab.id)}
            ondblclick={() => startRenameTab(tab.id)}
          >
            {@render tabIndicator(tab)}
            {#if detachedFrom(tab)}
              <span class="shrink-0 text-[#a59ac4]" role="img" aria-label={detachedFrom(tab)} data-annotate="detached-subagent">↳</span>
            {/if}
            {#if tab.kind === 'terminal'}
              <span class="shrink-0 font-mono text-[10px] {tab.id === activeTabId ? 'text-[#c0b0a4]' : 'text-[#666]'}">&gt;_</span>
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
          {#if !dot}
          <button
            type="button"
            class="shrink-0 w-5 h-5 rounded {tab.id === activeTabId ? 'text-[#c0b0a4]' : 'text-[#777]'} hover:bg-[#333] hover:text-[#ddd] {overlayClose ? 'absolute right-0.5 bg-[#2a2a2a]' : 'me-1'} {tab.id === activeTabId && !overlayClose ? '' : 'opacity-0 group-hover:opacity-100'}"
            aria-label="Close tab"
            data-tab-no-drag
            onclick={() => requestCloseTab(tab.id)}
          >×</button>
          {/if}
        </div>
      {/each}
    </div>
    <button
      type="button"
      class="shrink-0 {tabsOnLeft ? 'h-8' : 'w-8'} text-base text-[#8a8a8a] hover:text-[#e5e5e5] hover:bg-[#1d1d1d]"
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
      beside={tabsOnLeft}
    />
  {/if}
  <div class="flex flex-col flex-1 min-w-0 min-h-0">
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
  <ToolBar
    tools={activeTab ? toolsOf(activeTab).map((id) => {
      const list = id === 'subagents' ? subagentsOf(activeTab) : [];
      return { id, open: toolOpen(activeTab, id), shortcut: id === 'terminal' ? (isMac ? '⌘D' : 'Ctrl+Shift+D') : undefined, count: id === 'background' ? tasksOf(activeTab).length : list.length, alert: list.some(({ state }) => state === 'needs-answer') };
    }) : []}
    onToggle={toggleTool}
  />
  <!-- The terminal and the input area always stay in place at the same size, and the chat tab and new-tab screen are laid over them.
       Showing and hiding the input area depending on the kind of the front tab would change the cols / rows of the terminal behind.
       The overlaid side needs a z-index because ACE's gutter (z-index: 4) shows through on top -->
  <div class="relative flex-1 min-h-0 overflow-hidden" bind:this={tabArea} data-annotate="tab-area">
    <!-- While split, focus the pressed pane (in the capture phase, before the chat tab and the like inside) -->
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div class="absolute inset-0 isolate" bind:this={mainElement} data-annotate="tab-content" onpointerdowncapture={onPanePointerDown} onfocusin={onPaneFocusIn}>
      <!-- Terminals sit in the upper part of their pane, always keeping TERMINAL_INPUT_HEIGHT at the bottom for the input area
           (if the pane height changed with the focus, cols / rows would change). The shared input area lies over the focused terminal pane -->
      <div class="absolute inset-0 overflow-hidden" style="background-color: {TERMINAL_BG_COLOR};" bind:this={terminalHost}></div>
      {#each contentTabs as tab (tab.id)}
        <!-- Also placed in the focused terminal's pane (the shared input area lies over it), so the element stays when a press switches the front tab
             and its mousedown default can be prevented -->
        {#if tab.kind === 'terminal' && slotOfTab.has(tab.id)}
          <!-- A press switches the pane, and the shared input area moves here and takes the focus; the press's default must not take that focus away -->
          <!-- svelte-ignore a11y_no_static_element_interactions -->
          <div class="absolute border-t border-[#444] bg-[#1b1b1b]" style={inputAreaRect(slotOfTab.get(tab.id)!)} data-input-area-of={tab.id} onmousedown={(event) => event.preventDefault()}></div>
        {/if}
      {/each}
      <!-- Never hidden (editor.focus() in activateTab fails when hidden). A chat tab or an empty pane covers it when in front -->
      <div class="absolute border-t border-[#444]" style={inputAreaRect(focusedSlot)} bind:this={editorElement}></div>
      {#each contentTabs as tab (tab.id)}
        {#if tab.kind === 'launcher'}
          <NewTab bind:this={newTabs[tab.id]} active={tab.id === activeTabId} visible={slotOfTab.has(tab.id)} rect={paneRect(tab)} onOpen={(spec) => openTab(spec, tab.id, takeDraftFor(spec))} />
        {:else if tab.kind === 'chat'}
          <ChatTab
            bind:this={chatTabs[tab.id]}
            active={tab.id === activeTabId}
            visible={slotOfTab.has(tab.id)}
            rect={paneRect(tab)}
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
            askPermissions={tab.askPermissions ?? false}
            project={tab.project ?? false}
            subagentTools={tab.project && tab.draftId ? subagents.toolsFor(tab.draftId, tab.target) : undefined}
            subagents={subagentsOf(tab)}
            subagentsInPane={tab.id === activeTabId && toolOpen(tab, 'subagents')}
            tasksInPane={tab.id === activeTabId && toolOpen(tab, 'background')}
            approvals={tab.project ? approvals.filter((a) => a.parent === tab.draftId) : []}
            onAnswerApproval={(id, allow) => void subagents.answer(id, allow)}
            subagent={tab.subagent}
            mainTab={mainLink(tab)}
            onShowTab={activateTab}
            onTurnStart={() => subagents.turnStarted(tab.id)}
            onTurnEnd={tab.subagent ? (turn) => void subagents.turnEnded(tab.id, turn) : undefined}
            initialFromTop={tab.fromTop ?? false}
            generation={agentGeneration}
            allocateProcessId={() => nextAgentProcessId++}
            onTitleChange={(title) => setTabTitle(tab.id, title)}
            onAgentStateChange={(state) => setTabAgentState(tab.id, state)}
            onAttention={(attention) => notifyAttention(tab.id, attention)}
            onActivity={() => summarizer?.touch(tab.id)}
            onStateChange={() => {
              saver.schedule();
              syncOpenDrafts();
              saveUserNamingToSession(tab.id);
            }}
            onMoveSession={(move) => moveChatTab(tab, move)}
            onToolContext={(context) => (toolContexts = { ...toolContexts, [tab.id]: context })}
            onOpenSession={(session, draft) => openOtherSession(tab, session, draft)}
            {summaryBar}
            summaryAvailable={summaryConfig?.enabled ?? false}
            onToggleSummaryBar={() => (summaryBar = !summaryBar)}
            {sessionSummaries}
          />
        {/if}
      {/each}
      {#if split && tabs.length > 0}
        {#each slotsOf(grid) as slot (slot)}
          {#if !paneSlots.has(slot)}
            <!-- An empty pane. Pressing it adds a new tab screen to the visible group (tabs of other groups are not brought in) -->
            <div
              class="absolute z-20 flex items-center justify-center bg-[#1b1b1b] text-xs text-[#666] outline-none cursor-pointer"
              style={slotCss(slot)}
              role="button"
              tabindex="-1"
              aria-label="Open a new tab in this pane"
              data-empty-pane={slot}
              data-annotate="empty-pane"
              onclick={openInEmptyPane}
              onkeydown={(event) => {
                if (event.key === 'Enter' || event.key === ' ') {
                  event.preventDefault();
                  openInEmptyPane();
                }
              }}
            >Click to open a new tab</div>
          {/if}
          <!-- The pane frame. Highlights the focused pane; presses go through to the pane below -->
          <div class="absolute z-30 pointer-events-none {slot === focusedSlot ? 'pane-frame-focused' : 'pane-frame'}" style={slotCss(slot)}></div>
        {/each}
      {/if}
      {#if ready && tabs.length === 0}
        <!-- When there are no tabs at all, show the same thing as the new-tab screen (nothing in the tab bar).
             A tab opened here is appended at the end -->
        <NewTab active={true} onOpen={(spec) => openTab(spec, undefined, takeDraftFor(spec))} />
      {/if}
    </div>
    <!-- The tool panes of all tabs; those of the tabs behind stay, hidden, so that nothing in them starts over -->
    {#each contentTabs as tab (tab.id)}
      {@const front = tab.id === activeTabId}
      {@const context = toolContexts[tab.id]}
      {#each toolsOf(tab) as id (id)}
        {@const open = toolOpen(tab, id)}
        {#if open || (id === 'terminal' && tab.side) || (id === 'preview' && tab.file)}
          <ToolPane
            {id}
            box={toolBox(tab, id)}
            visible={front && open}
            detail={id === 'preview' ? tab.file?.path : id === 'terminal' ? terminalDetail(tab) : ''}
            closeLabel={id === 'terminal' ? 'Close the terminal' : undefined}
            onClose={() => closeTool(tab, id)}
            onDragStart={(event) => startPaneDrag(event, id)}
          >
            {#if id === 'terminal' && tab.side}
              <SideTerminal
                bind:this={sideTerminals[tab.id]}
                id={tab.side.shellId}
                target={tab.target}
                cwd={tab.side.cwd}
                generation={tab.side.generation}
                active={front && open}
                focusOnOpen={tab.side.focus}
                onClose={() => closeSide(tab)}
              />
            {:else if id === 'files'}
              {@const base = filesBase(tab)}
              {#if base === undefined}
                <div class="px-3 py-2 text-[#888]">The files are shown once the agent has started</div>
              {:else}
                {#key base}
                  <FileExplorer
                    target={tab.target}
                    {base}
                    project={context?.project ?? tab.subagent?.project ?? null}
                    revision={context?.filesRevision ?? 0}
                    selected={tab.file?.base === base ? tab.file?.path : undefined}
                    onOpen={(path, where) => openFile(tab, base, path, where)}
                    onInsert={(path) => chatTabs[tab.id]?.insertPath(path)}
                    onType={(path) => typePath(tab, path)}
                  />
                {/key}
              {/if}
            {:else if id === 'preview' && tab.file}
              <FilePreview bind:this={previews[tab.id]} target={tab.target} base={tab.file.base} path={tab.file.path} revision={context?.filesRevision ?? 0} />
            {:else if id === 'preview'}
              <div class="px-3 py-2 text-[#888]">Choose a file in the Files pane</div>
            {:else if id === 'subagents'}
              <SubagentList subagents={subagentsOf(tab)} onShow={activateTab} />
            {:else if id === 'background'}
              <TaskList tasks={tasksOf(tab)} active={front && open} />
            {/if}
          </ToolPane>
        {/if}
      {/each}
    {/each}
    {#each frontArrangement.dividers as divider (`${divider.kind}:${divider.kind === 'row' ? divider.column : ''}:${divider.index}`)}
      <!-- svelte-ignore a11y_no_static_element_interactions -->
      <div
        class="absolute touch-none bg-[#333] hover:bg-[#666] {divider.kind === 'column' ? 'cursor-col-resize' : 'cursor-row-resize'}"
        style={boxCss(divider.box)}
        onpointerdown={(event) => startPaneResize(event, divider)}
        data-pane-divider={divider.kind}
      ></div>
    {/each}
    {#if paneDrop}<div class="pointer-events-none absolute border-2 border-[#3c82dc] bg-[#3c82dc]/20" style={boxCss(paneDrop)} data-annotate="pane-drop"></div>{/if}
  </div>
  </div>
</div>

{#if showSettings}
  <SettingsModal onClose={() => (showSettings = false)} onSaved={reloadSettings} suspended={showAbout || showLicenses} />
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
