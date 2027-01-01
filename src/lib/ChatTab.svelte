<script lang="ts">
  import { agentState, isUnanswered, isWaitingForInput, type AgentState } from '$lib/chat/waiting';
  import { AttentionTracker, type Attention } from '$lib/chat/attention';
  import { isAtBottom, shouldFollowBottom, type ScrollMetrics } from '$ai-chat/scroll.ts';
  import { followTarget, movedOn, stopsAtReply } from '$lib/chat/reply-follow';
  import { chatSummaryText } from '$lib/tab-summary';
  import { onMount, onDestroy, tick, untrack } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import { listen, type UnlistenFn } from '@tauri-apps/api/event';
  import { AGENT_LABELS, LOCAL_TARGET, type TargetInfo } from '$lib/tab-spec';
  import { attachmentNote, movedSessionMessage, transferNotes, type TransferNote, type TransferResult } from '$lib/chat/transfer';
  import { createProtocol, formatAge, formatElapsed, modelChoices, type ChatAgent } from '$lib/chat';
  import { parsePersistentSessions, type PersistentSummary } from '$lib/chat/persistent';
  import Markdown from '$lib/chat/Markdown.svelte';
  import ChatActionIcon from '$lib/chat/ChatActionIcon.svelte';
  import { addInputTab, initialInputTabs, inputTabsDraft, MAX_INPUT_TABS, switchInputTab, type InputTabs } from '$lib/chat/input-tabs';
  import QuestionCard from '$lib/chat/QuestionCard.svelte';
  import MessageQueue from '$lib/chat/MessageQueue.svelte';
  import BackgroundTasks from '$lib/chat/BackgroundTasks.svelte';
  import SessionPicker from '$lib/chat/SessionPicker.svelte';
  import type { SavedSessionSummaries } from '$lib/chat/session-summaries';
  import ChatMenu from '$lib/chat/ChatMenu.svelte';
  import UsageBars from '$lib/chat/UsageBars.svelte';
  import { addQueued, createQueued, hasEarlier, hasSendable, holdQueued, mergeUp, pauseOf, releaseBehind, resumeQueued, takeNext, type HoldReason, type QueuedMessage } from '$lib/chat/queue';
  import { isExternalLink, LINK_ATTRIBUTE } from '$ai-chat/markdown.ts';
  import { COPY_BUTTON_CLASS, handleCopyClick } from '$ai-chat/copy.ts';
  import { PROJECT_INSTRUCTIONS } from '$lib/projects/instructions';
  import { createProjectTools, PROJECT_TOOL_SERVER } from '$lib/projects/tools';
  import type { PendingApproval, SubagentTools, TurnEnd } from '$lib/projects/subagents';
  import ProjectPicker from '$lib/projects/ProjectPicker.svelte';
  import { projectOfSession, type ProjectEntry, type RowSession } from '$lib/projects/project-list';
  import type { ToolContext } from '$lib/tool-panes';
  import ApprovalCard from '$lib/projects/ApprovalCard.svelte';
  import SubagentBar, { type SubagentLink } from '$lib/projects/SubagentBar.svelte';
  import { ruleText } from '$lib/chat/rule-text';
  import ToolInput from '$lib/chat/ToolInput.svelte';
  import DiffCounts from '$lib/chat/DiffCounts.svelte';
  import { editDiff, type FileDiff } from '$lib/chat/edit-diff';
  import CopyMarkdownButton from '$lib/chat/CopyMarkdownButton.svelte';
  import { clearHighlights, findMatches, paintHighlights, revealRange } from '$lib/chat/find';
  import { openUrl } from '@tauri-apps/plugin-opener';
  import { commandCompletions, isCommandPrefix, isResumeCommand, matchesCommand, withAppCommands } from '$lib/chat/slash-commands';
  import { attachmentMarker, extensionForMime, imageFiles, isImagePath, quotePath } from '$lib/chat/attachments';
  import type { BackgroundTask, ChatHost, ChatProtocol, ContextUsage, Item, ModelChoice, NoteLevel, PermissionDecision, PermissionItem, PermissionSuggestion, QuestionItem, RateLimitWindow, RemoteControlState, SessionInfo, SessionSummary, SlashCommand } from '$ai-chat/types.ts';

  type Props = {
    // The tab of the focused pane (it receives keys, search, Esc and the input focus)
    active: boolean;
    // Whether it is shown (while split into panes, tabs other than the focused one are shown too). Defaults to active
    visible?: boolean;
    // The pane's position and size (CSS left / top / width / height). Defaults to filling the tab area
    rect?: string;
    // Name of the connection target (a target in config.yaml, or local)
    target: string;
    // Agent to launch in this tab
    agent: ChatAgent;
    // Text to put in the input box from the start
    presetMessage?: string;
    // Text to send as soon as the agent is ready after the first launch (--submit on the command line). Not put in the input box
    initialSubmit?: string;
    initialCwd?: string;
    // ID of the session to resume on the first launch (a session moved from another target, or a reopened tab)
    initialResume?: string;
    // ID of the persistent session to attach to on the first launch (a reopened tab; only when persistent)
    initialAttach?: string;
    // Note to show after the first launch, once the resumed conversation has been laid out
    initialNotes?: TransferNote[];
    // Generation returned by agent_reset. Passed with agent_start so it can be told apart from launch requests sent by the page before a reload
    generation: number;
    // Process IDs are numbered for the whole page (no duplicates across tabs, and never reused)
    allocateProcessId: () => number;
    onTitleChange: (title: string) => void;
    // Avatar of the connection target (img src). Shown at the top of the conversation. Not shown if absent
    avatar?: string;
    // Called when the agent's state changes (for the tab bar indicator and color)
    onAgentStateChange?: (state: AgentState) => void;
    // A reply ended, or a permission request / question arrived (chat/attention.ts). The page decides whether to show a notification
    onAttention?: (attention: Attention) => void;
    // Called after the session record has been moved to another target. The page replaces this tab with one that resumes at the destination
    onMoveSession?: (move: { target: string; cwd: string; resume: string; notes: TransferNote[]; message: string; model: string }) => void;
    // What the tool panes of this tab need to know
    onToolContext?: (context: ToolContext) => void;
    // These are shown in their tool panes, so not here
    subagentsInPane?: boolean;
    tasksInPane?: boolean;
    // In a project tab: a session of another agent was chosen in the list. The page opens it in the place of this tab
    // Returns why it could not. draft is read when this tab is about to be replaced; null: it has to stay
    onOpenSession?: (session: RowSession, draft: () => string | null) => Promise<string | void>;
    // Model for the first launch (the one chosen in the tab before the move). Empty means the default model
    initialModel?: string;
    // Persistent session (only Claude on an ssh target). Runs the agent detached on the target,
    // and keeps it running even when the tab is closed or the connection drops. On reattach, it replays the output so far and then continues
    persistent?: boolean;
    // Ask for permissions even if the target skips them (a session handed over by another program)
    askPermissions?: boolean;
    // The main session of a project tab: runs in the projects root with the app's tools (src/lib/projects/)
    project?: boolean;
    // In a project tab: what its tools do with sub-agents, and the open ones to show
    subagentTools?: SubagentTools;
    subagents?: SubagentLink[];
    // What the user is asked before a sub-agent starts (this project tab's own)
    approvals?: PendingApproval[];
    onAnswerApproval?: (id: number, allow: boolean) => void;
    // In a sub-agent's tab: the main tab, if it is open
    mainTab?: SubagentLink;
    subagent?: { project: string; readOnly: boolean };
    onShowTab?: (tabId: number) => void;
    // A turn started, or ended (also one the agent began by itself, and one cut off by the end of the process)
    onTurnStart?: () => void;
    onTurnEnd?: (turn: TurnEnd) => void;
    // Show all of the initialResume session's conversation from the beginning (the --from-top command-line option)
    initialFromTop?: boolean;
    // Called when the conversation grows or a response ends (schedules generation of the tab name and summary; tab-summary.ts)
    onActivity?: () => void;
    // Called when the state saved for reopening (snapshot) changes (tab-state.ts)
    onStateChange?: () => void;
    // Whether the summary bar (the strip below the tab bar) is shown / can be toggled (whether tabSummary is enabled in config.yaml).
    // It becomes an item in the ⋮ menu. The page holds the state
    summaryBar?: boolean;
    summaryAvailable?: boolean;
    onToggleSummaryBar?: () => void;
    // Tab names and summaries remembered per session. Shown in the list of sessions to resume
    sessionSummaries?: SavedSessionSummaries;
  };
  let { active, visible, rect, target, avatar, agent, presetMessage, initialSubmit, initialCwd, initialResume, initialAttach, initialNotes, initialModel, persistent = false, askPermissions = false, project = false, subagentTools, subagents = [], approvals = [], onAnswerApproval, mainTab, subagent, onShowTab, onTurnStart, onTurnEnd, initialFromTop = false, generation, allocateProcessId, onTitleChange, onAgentStateChange, onAttention, onMoveSession, onToolContext, subagentsInPane = false, tasksInPane = false, onOpenSession, onActivity, onStateChange, summaryBar = false, summaryAvailable = false, onToggleSummaryBar, sessionSummaries }: Props = $props();
  const remote = target !== LOCAL_TARGET;
  const agentLabel = AGENT_LABELS[agent];
  // Replaced by the list the agent reports once it launches (Claude)
  let models = $state<ModelChoice[]>(modelChoices(agent));
  // Slash commands to complete in the input box
  let commands: SlashCommand[] = withAppCommands([]);

  let items = $state<Item[]>([]);
  // For displaying the relative time of the last response. The display never changes more finely than 10 seconds, so tick at that interval
  let now = $state(Date.now());
  const clock = setInterval(() => (now = Date.now()), 10_000);
  const lastResultIndex = $derived(items.findLastIndex((item) => item.kind === 'result'));
  // Contents of ACE. Synced via the change event to decide whether the Send button is enabled
  let input = $state('');
  // Tabs of the input box (CYBERNEURA-DEV-1486, chat/input-tabs.ts). ACE shows only the front tab's text; the text of the tabs behind is held here
  let inputTabs = $state<InputTabs>(initialInputTabs());
  let cwdInput = $state(initialCwd ?? '');
  let model = $state(untrack(() => initialModel) ?? '');
  let busy = $state(false);
  // While a stop has been requested and we are waiting for the end of the turn
  let stopping = $state(false);
  // After Send is pressed, while waiting for attachments to finish (the input box is closed)
  let sending = $state(false);
  // Instructions sent while waiting for a response. Each time the agent can accept input, the oldest one is sent, one at a time
  let queue = $state<QueuedMessage[]>([]);
  // Number of times the queue was held, and why last. When sending, tells whether Stop / Restart happened while waiting for attachments after Queue was pressed
  let holdSerial = 0;
  let lastHold: HoldReason = 'stop';

  // Only what is in the queue now is held. Resume, or the next message of the user, releases it
  function holdQueue(reason: HoldReason) {
    holdQueued(queue, reason);
    lastHold = reason;
    holdSerial++;
  }
  // Sequence number of the sent turn. If the turn changed while awaiting during a stop, do not stop the next turn
  let turnSerial = 0;
  // Whether the user pressed Stop in the current turn (its end is not notified). Not cleared with stopping: that one is
  // cleared when the turn ends, before the end is judged
  let turnStopped = $state(false);
  let stopTimer: ReturnType<typeof setTimeout> | null = null;
  let running = $state(false);
  // Whether the agent can accept messages (Codex waits for the thread to start)
  let ready = $state(false);
  // Whether output has arrived from the current process (a condition for auto-sending the queue; DispatchState in queue.ts)
  let responded = $state(false);
  // During an agent_stop / agent_start round trip. A rerun during this time is rejected, because it would create a process nobody stops
  let starting = $state(false);
  // Waiting for the agent_start response of a new process. Output can arrive before the response, so treat it as launching without waiting for running
  let launching = $state(false);
  let session = $state<SessionInfo | null>(null);
  let usage = $state<string | null>(null);
  let rateLimits = $state.raw<RateLimitWindow[]>([]);
  let contextUsage = $state.raw<ContextUsage | null>(null);
  // Whether Claude Code's sandbox is enabled. When unknown (remote targets, Codex) it is null and nothing is shown
  let sandbox = $state<boolean | null>(null);
  // While the sandbox setting is being written. If pressed again during this time, do not overlap the setting write and the relaunch
  let sandboxChanging = $state(false);
  // State of Remote Control (/remote-control). null when not connected
  let remoteControl = $state<RemoteControlState | null>(null);
  // Claude Code's permission mode (used for the plan badge)
  let permissionMode = $state<string | null>(null);
  // Tasks running in the background (Claude). They belong to the process, so they are cleared on relaunch and on exit
  let backgroundTasks = $state<BackgroundTask[]>([]);
  // Number of app-side commands (/plan etc.) in progress. Instructions sent during this time are queued and sent after they finish
  // (so an instruction meant for plan mode is not sent in the previous mode before /plan)
  let commandsRunning = $state(0);
  // Sequence number of sandbox state reads. A read that started before a toggle must not overwrite the toggled value with its result
  let sandboxRead = 0;
  // Past sessions that can be resumed. The list is shown on screen until the conversation starts
  let pastSessions = $state<SessionSummary[]>([]);
  // In a project tab: the projects on the target, shown in the same place together with the sessions
  let projectList = $state<ProjectEntry[]>([]);
  // ID of the persistent session this tab is (or was) attached to. The directory name on the target
  let persistentId = $state<string | null>(null);
  // The agent of the attached persistent session has exited. There is nothing to reattach to
  let persistentEnded = $state(false);
  // A persistent session this tab newly launched and has not sent anything to yet. Only this may be ended when the tab closes
  // (not judged by the items on screen: during a reattach, the screen is empty even for a session with a conversation).
  // Cleared after a disconnect, since another tab may have attached and be using it. Even when ending it, check on the target that it is unused (only_unused)
  let persistentFresh = false;
  // The current process received the end of replay (beckwell_live) from the persistent session relay. A new session that disconnects before it arrives
  // is treated as having failed to launch (when ssh or cd fails, no session exists on the target)
  let persistentReached = false;
  // Other persistent sessions running on the target. Listed as attach targets until the conversation starts
  let runningSessions = $state<PersistentSummary[]>([]);
  // There is a persistent session attached (or one that can be reattached). Enter in the cwd field does not relaunch
  // (relaunching ends the current session; only the End and Restart buttons end it)
  const persistentLive = $derived(persistent && persistentId !== null && !persistentEnded);
  // The connection dropped (or attaching failed) and it can be reattached
  const canReconnect = $derived(persistent && !running && !starting && persistentId !== null && !persistentEnded);
  // While /resume is showing the list, even in the middle of a conversation
  let sessionPickerOpen = $state(false);
  // While /resume is reading the list
  let sessionPickerLoading = $state(false);
  const choosingSession = $derived(sessionPickerOpen || sessionPickerLoading);
  let sessionPicker = $state<{ focusFilter: () => void }>();
  // While waiting for an answer to a permission prompt or question, it is the user's turn (`isWaitingForInput`). Do not show that the agent is working;
  // tell the page so it marks the tab bar (so the user notices even if a tab behind is waiting)
  const waitingForInput = $derived(isWaitingForInput(items));
  const showActivity = $derived(busy && !waitingForInput);
  // A card can be answered whatever the agent of this tab is doing
  const currentAgentState = $derived(approvals.length > 0 ? 'needs-answer' : agentState({
    // From the persistent session's end notice until agent_exit, there is nowhere to deliver an answer even while running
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
  const attentionTracker = new AttentionTracker();
  // Placed before the effect that sends the queue, so the end of a turn is seen before the next instruction makes it busy again
  $effect(() => {
    const attention = attentionTracker.update({
      state: currentAgentState,
      unanswered: items.filter(isUnanswered).length + approvals.length,
      live: ready,
      busy,
      stopped: turnStopped,
      continues: (hasSendable(queue) && !choosingSession) || sending || commandsRunning > 0,
    });
    if (attention) untrack(() => onAttention?.(attention));
  });
  // Tells the end of a turn once: by its result, or by busy dropping without one (the process ended, or it was restarted).
  // Placed before the effect that clears turnStopped
  let endedResult: Item | undefined;
  let turnOpen = false;
  $effect(() => {
    const result = items.findLast((item) => item.kind === 'result' && item.at !== null);
    const isBusy = busy;
    untrack(() => {
      if (result?.kind === 'result' && result !== endedResult) {
        endedResult = result;
        turnOpen = false;
        const completed = result.finalText !== undefined || /^(success|completed|end_turn)\b/.test(result.summary);
        endTurn(turnStopped ? 'stopped' : completed ? 'finished' : 'failed', result.finalText);
      } else if (isBusy) {
        turnOpen = true;
      } else if (turnOpen) {
        turnOpen = false;
        endTurn(turnStopped ? 'stopped' : 'failed');
      }
    });
  });

  function endTurn(outcome: TurnEnd['outcome'], finalText?: string) {
    filesRevision++;
    if (!onTurnEnd) return;
    // Without a final text, what it wrote last in this turn. For a failure, also the reason
    const turn = items.slice(items.findLastIndex((item) => item.kind === 'user') + 1);
    const texts = turn.flatMap((item) => (item.kind === 'text' && item.text.trim() ? [item.text] : []));
    const errors = outcome === 'failed' ? turn.flatMap((item) => (item.kind === 'note' && item.level === 'error' ? [`Error: ${item.text}`] : [])) : [];
    const text = [finalText || texts.at(-1) || '', ...errors].filter(Boolean).join('\n\n');
    onTurnEnd({ outcome, text, sessionId: session?.sessionId || null, backgroundTasks: backgroundTasks.length });
  }

  // Not called on every streaming delta (only the item count and the waiting-for-response toggle are watched).
  // It is sent once things go quiet, so the final state is sent when busy drops at the end of a response
  $effect(() => {
    void items.length;
    void busy;
    untrack(() => onActivity?.());
  });
  const activityText = $derived(stopping ? 'Stopping…' : `${agentLabel} is working…`);
  // Whether the conversation has started. If there are only notes and app-side commands (/status etc.), it has not started yet
  const startsConversation = (item: Item) => item.kind !== 'note' && item.kind !== 'command';
  const showPastSessions = $derived(
    (pastSessions.length > 0 || projectList.length > 0) && (sessionPickerOpen || !items.some(startsConversation)),
  );
  const showRunningSessions = $derived(runningSessions.length > 0 && !items.some(startsConversation));
  let logElement: HTMLDivElement;
  let findInput = $state<HTMLInputElement>();
  let editorElement: HTMLDivElement;
  let editor: any;

  // ID of the current process. Renumbered on every restart, so leftover events from old processes are discarded
  let processId = 0;
  // Interpreter of communication with the current process. It holds per-process state such as the thread ID, so it is recreated on every launch
  let protocol: ChatProtocol | null = null;
  // Marker for stopping the process when the agent_start response arrives after the tab has been closed
  let destroyed = false;
  // Record so that running is not set back to true when agent_exit arrives before the agent_start response
  let exitedId = 0;
  // ID of the past session the current process was launched to resume
  // $state because it is used to show the Move button
  let processResume = $state<string | null>(null);
  // Value of the cwd field when the current process was launched. The list of past sessions is for this directory
  let processCwd = $state('');
  // Working directory reported by the agent (when launched remotely without one specified, processCwd is empty and only this is known)
  let reportedCwd = $state('');
  // The first launch is over, so the directory is as known as it gets
  let launchedOnce = $state(false);
  let rootElement = $state<HTMLDivElement>();
  // Note to show after the resumed conversation has been laid out, when the process was relaunched after a stop
  let restartNote: string | null = null;
  // Note for a session moved from another target. Like restartNote, shown after the resumed conversation has been laid out
  let pendingNotes: TransferNote[] = untrack(() => initialNotes ?? []);
  const unlisteners: UnlistenFn[] = [];

  function push(item: Item) {
    items.push(item);
    scrollToBottom();
  }

  function note(text: string, level: NoteLevel = 'info') {
    push({ kind: 'note', text, level });
  }

  // Laying out a past conversation adds hundreds of items in a row, so scroll only once per screen update
  let scrollScheduled = false;
  // Whether the end of the conversation is being read. Stops when the user scrolls up and resumes on returning to the bottom (scroll.ts).
  // We want to decide based on the position before items are added, so record it on every scroll (measured after adding, it looks as far from the end as was added)
  let followBottom = true;
  // The automatic scroll stopped at the first line of a reply longer than the screen (chat/reply-follow.ts)
  let heldAtReply = false;
  // The reply the user went past to the end by themselves. Its first line no longer stops the scrolling, so what comes after it is shown
  let passedReply: Element | undefined;
  // initialFromTop holds until the conversation passed when opening has been laid out. Opening it again later is like any other session
  let openFromTop = untrack(() => initialFromTop);
  // Where to stay once the past conversation being opened has been laid out. null: follow the end
  let openingAt: 'start' | 'lastMessage' | null = null;
  let lastScroll: ScrollMetrics = { scrollTop: 0, scrollHeight: 0, clientHeight: 0 };
  function readScroll(): ScrollMetrics {
    const { scrollTop, scrollHeight, clientHeight } = logElement;
    return { scrollTop, scrollHeight, clientHeight };
  }
  function handleLogScroll() {
    const metrics = readScroll();
    // While a past conversation is being opened, the emptied log looks as if the user had returned to the bottom
    if (openingAt === null) {
      followBottom = shouldFollowBottom(followBottom, lastScroll, metrics);
      if (movedOn(heldAtReply, lastScroll, metrics)) {
        // On the way they are reading, so the next reply must not pull them away
        if (isAtBottom(metrics)) passedReply = lastReply();
        else followBottom = false;
      }
    }
    lastScroll = metrics;
  }

  /** Follow the output again, wherever the user had scrolled to */
  function startFollowing() {
    followBottom = true;
    heldAtReply = false;
    passedReply = undefined;
  }

  /** How far above its first line a message is placed below the top of the log */
  const messageMargin = () => parseFloat(getComputedStyle(logElement).fontSize);

  /** The scrollTop that puts an element of the conversation near the top of the log */
  function scrollTopOf(element: Element): number {
    return logElement.scrollTop + element.getBoundingClientRect().top - logElement.getBoundingClientRect().top - messageMargin();
  }

  const lastReply = (): Element | undefined => [...logElement.querySelectorAll('[data-reply]')].pop();

  function replyTop(): number | null {
    if (!stopsAtReply(items)) return null;
    const reply = lastReply();
    return reply && reply !== passedReply ? scrollTopOf(reply) : null;
  }

  // Follow the output only while the user is following it. Do not move while reading the middle of the history.
  // Stops when the first line of the newest reply reaches the top (until the user goes past it to the end). force goes to the end in any case
  let forceScheduled = false;
  async function scrollToBottom(force = false) {
    if (force) startFollowing();
    // While looking at a search match, do not pull back to the end on streaming renders
    if (!followBottom || (findOpen && findCount > 0)) return;
    forceScheduled ||= force;
    if (scrollScheduled) return;
    scrollScheduled = true;
    await tick();
    scrollScheduled = false;
    const toEnd = forceScheduled;
    forceScheduled = false;
    // Do not scroll if the user went back up while waiting
    if (!followBottom || !logElement) return;
    const { top, held } = followTarget(readScroll(), toEnd ? null : replyTop());
    heldAtReply = held;
    logElement.scrollTo({ top });
    // scroll events arrive batched per screen update, so if the user scrolls up right after we scroll here,
    // the event carries only the position after their scroll. Remember where we scrolled to and detect the decrease from there
    lastScroll = readScroll();
  }

  // Once the past conversation has been laid out: go to its beginning, or put the first line of the last message (the agent's or the
  // user's) near the top, so a long reply can be read from its beginning. When what follows is shorter than the screen, this is the end
  async function placeOpened(id: number, at: 'start' | 'lastMessage') {
    await tick();
    // Something was sent in the meantime (--submit): stay with that
    if (id !== processId || followBottom || !logElement) return;
    const message = [...logElement.querySelectorAll('[data-message]')].pop();
    if (at === 'start') {
      logElement.scrollTop = 0;
    } else if (message) {
      logElement.scrollTop = scrollTopOf(message);
    }
    // No scroll event arrives when the conversation fits on the screen
    handleLogScroll();
  }

  // The launch failed before the conversation could be laid out
  function abandonOpening() {
    if (openingAt === null) return;
    openingAt = null;
    startFollowing();
  }

  function setTitle(cwd: string | null) {
    // Local Windows paths (C:\...) are separated by \
    const separator = cwd && /^[A-Za-z]:[\\/]/.test(cwd) ? /[\\/]+/ : /\/+/;
    const directory = cwd ? cwd.split(separator).filter(Boolean).pop() || cwd : '';
    if (remote) onTitleChange(directory ? `${target}: ${directory}` : target);
    else if (directory) onTitleChange(directory);
  }

  // Channel for communicating with process id. Keeps responses from the previous process from rewriting the current screen state after a restart
  function createHost(id: number): ChatHost {
    const current = () => id === processId;
    let writeQueue: Promise<boolean> = Promise.resolve(true);
    return {
      // Show empty, so that after a restart the continuation of the previous process's work (e.g. after reading the record) does not rewrite the current items
      get items() {
        return current() ? items : [];
      },
      push: (item) => current() && push(item),
      note: (text, level) => current() && note(text, level),
      scrollToBottom: () => current() && scrollToBottom(),
      // Tauri's invoke does not guarantee arrival order when called concurrently, so send the next write only after the previous one finishes
      // (so a message sent right after switching models does not arrive before the switch)
      write(payload) {
        const written = writeQueue.then(async () => {
          if (!current()) return false;
          try {
            await invoke('agent_write', { id, line: JSON.stringify(payload) });
            return true;
          } catch (e) {
            if (current()) {
              note(String(e), 'error');
              // The turn ends here, and the rest of the queue would be lost one after another in the same way
              holdQueue('write');
            }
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
        if (value) openFromTop = false;
        if (value && processResume === null) loadPastSessions(id);
        if (value && project) loadProjects(id);
        if (value && persistent) loadRunningSessions(id);
        if (value && restartNote) {
          note(restartNote);
          restartNote = null;
        }
        if (value && pendingNotes.length > 0) {
          pendingNotes.forEach((n) => note(n.text, n.level));
          pendingNotes = [];
        }
        if (value && openingAt) {
          placeOpened(id, openingAt);
          openingAt = null;
        }
      },
      setSession: (value) => current() && (session = value),
      setUsage: (value) => current() && (usage = value),
      setRateLimits: (value) => current() && (rateLimits = value),
      setContextUsage: (value) => current() && (contextUsage = value),
      // When no working directory was specified remotely, this is the first time the actual directory is known
      setWorkingDirectory: (cwd) => {
        if (!current()) return;
        reportedCwd = cwd ?? '';
        setTitle(cwd);
      },
      setCommands: (value) => current() && (commands = withAppCommands([...(protocol?.hostCommands ?? []), ...value])),
      // Keep the selection even if a model not in the list is selected (it is passed to --model on the next launch)
      setModels: (value) => current() && value.length > 0 && (models = value),
      clear: () => {
        if (!current()) return;
        items = [];
        startFollowing();
        // The session ID of a restarted conversation is not known until the next init event.
        // If relaunching before then (sandbox toggle), do not resume the cleared conversation
        session = null;
        processResume = null;
      },
      restart: (text) => current() && restartAfterInterrupt(text),
      interruptFailed: (text) => {
        if (!current()) return;
        note(text, 'error');
        endStopping();
        turnStopped = false;
      },
      setRemoteControl: (value) => {
        if (!current()) return;
        remoteControl = value;
        // Do not end, as unused on tab close, a persistent session meant to be continued from another device via Remote Control
        // (messages sent from claude.ai are not left in in.jsonl, so the unused check on the target cannot tell)
        if (value) persistentFresh = false;
      },
      setPermissionMode: (value) => current() && (permissionMode = value),
      setBackgroundTasks: (value) => current() && (backgroundTasks = value),
      // Settings files on remote targets cannot be written (/sandbox only shows the state)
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

  async function loadProjects(id: number) {
    const resumed = processResume;
    try {
      const list = await invoke<ProjectEntry[]>('project_list', { target });
      if (id !== processId) return;
      projectList = list;
      if (resumed) currentProject = projectOfSession(list, resumed) ?? currentProject;
    } catch (e) {
      // The sessions are listed anyway
      if (id === processId) note(`Could not list the projects: ${e}`);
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

  // End the persistent session's agent on the target (Claude Code's session record remains, so it can be resumed later).
  // onlyUnused ends it only when nobody has used it yet (kept if it has been used).
  // null when it could not be ended (it may still remain on the target, so the caller must not discard the ID)
  async function stopPersistent(id: string, onlyUnused = false): Promise<'stopped' | 'kept' | null> {
    try {
      return (await invoke<boolean>('persistent_session_stop', { target, id, onlyUnused })) ? 'stopped' : 'kept';
    } catch (e) {
      note(`Could not end the persistent session ${id.slice(0, 8)}. It may still be running on ${target}: ${e}`, 'error');
      return null;
    }
  }

  // resume is the ID of the session to resume. Absent means a new session.
  // attach is the ID of the persistent session to attach to (persistent-session tabs only).
  // When switching to a different one from the current persistent session, the current one is ended if nobody has used it, and left on the target if it has been used
  // (it can be reattached from the list). Only with end (the Restart button) is the one this tab is attached to ended even if it has been used.
  // After a disconnect another tab may have taken it over, so even with end it is kept if in use.
  // relaunch means the app itself restarts the agent in the middle of this session, so the screen stays at the end.
  // Returns whether the agent was launched
  async function startSession(resume: string | null = null, attach: string | null = null, end = false, relaunch = false): Promise<boolean> {
    if (starting || moving) return false;
    starting = true;
    // When the user restarts the agent or opens another session, do not silently start sending what was queued for the one before.
    // The first launch, a relaunch by the app and a reconnection go on with the same work
    if (launchedOnce && !relaunch && !(attach !== null && attach === persistentId)) holdQueue('restart');
    try {
      const wasConnected = running;
      if (running) {
        await invoke('agent_stop', { id: processId });
        running = false;
      }
      if (destroyed) return false;
      const nextPersistentId = persistent ? (attach ?? crypto.randomUUID()) : null;
      // Reattaching to the same persistent session. Tasks keep running on the target, so keep the last list until the replay replaces it
      // (do not clear it even if attaching fails. If the list is not empty, the record has task events and the replay always resends them)
      const sameSession = attach !== null && attach === persistentId && !persistentEnded;
      if (persistentId && persistentId !== nextPersistentId && !persistentEnded) {
        const previous = persistentId;
        // Keep sessions that have Remote Control connected, since they may be in use on another device (End and the ✕ in the list do end them)
        const result = remoteControl && !(end && wasConnected) ? 'kept' : await stopPersistent(previous, !(end && wasConnected));
        // If it could not be ended, do not start a new one (leave it so the user can go back to the current session with Reconnect / End)
        if (result === null || destroyed) return false;
        // The screen is cleared after this, so show it after the launch finishes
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
      const fromTop = openFromTop && resume !== null && resume === initialResume;
      openingAt = resume === null || relaunch ? null : fromTop ? 'start' : 'lastMessage';
      followBottom = openingAt === null;
      heldAtReply = false;
      session = null;
      contextUsage = null;
      busy = false;
      turnStopped = false;
      ready = false;
      responded = false;
      pastSessions = [];
      projectList = [];
      closeSessionPicker();
      // Do not keep the commands reported by the previous process (including per-working-directory skills) until the new process reports
      commands = withAppCommands([]);
      remoteControl = null;
      permissionMode = null;
      if (!sameSession) backgroundTasks = [];
      // Commands of the previous process are not counted even when they finish (dispatch tells them apart by processId)
      commandsRunning = 0;
      processResume = resume;
      // Do not let the sub-terminal use the working directory reported by the previous process as its cwd
      reportedCwd = '';
      // The root can be moved in the settings between launches, so ask every time
      if (project) cwdInput = await invoke<string>('projects_prepare', { target });
      if (destroyed) return false;
      const cwd = cwdInput || null;
      // Output can arrive before the launch response, so create it first
      protocol = createProtocol(agent, createHost(id), {
        resume,
        // Pass the same cwd as the agent launch, so it reads the records of the same directory
        readClaudeSessions: (sessionId) => invoke<string>('claude_sessions', { target, cwd, sessionId, full: fromTop }),
        fullHistory: fromTop,
        persistent,
        model: model || null,
        ...(project ? { hostTools: createProjectTools({ invoke: (command, args) => invoke(command, { target, ...args }), session: projectSession, subagents: subagentTools, onProject: (name) => (currentProject = name) }), threadParams: { developerInstructions: PROJECT_INSTRUCTIONS } } : {}),
        // Without 'never', a command leaves the sandbox once an approval is given, which Codex can do by itself (approvals_reviewer: auto_review)
        ...(subagent?.readOnly ? { threadParams: { sandbox: 'read-only', approvalPolicy: 'never' }, requireNoMcpTools: true, mcpToolsRemainMessage: (servers: string[]) => `A read-only sub-agent does not start while MCP servers offer tools, because those run outside its sandbox (${servers.join(', ')})` } : {}),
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
        askPermissions,
        persistent: nextPersistentId ? { id: nextPersistentId, attach: attach !== null } : null,
        readOnly: subagent?.readOnly ?? false,
        project: project ? { instructions: PROJECT_INSTRUCTIONS, toolServer: PROJECT_TOOL_SERVER } : null,
      });
      if (destroyed) {
        await invoke('agent_stop', { id });
        // A new persistent session that has not been sent anything is ended, since nobody will attach to it
        if (nextPersistentId && attach === null) void stopPersistent(nextPersistentId, true);
        return false;
      }
      // null when no working directory was specified remotely. Leave the cwd field empty so Restart also launches without one.
      // Also null when attached to a persistent session (we do not move to the directory it was launched in). The cwd field keeps the session's value entered before attaching
      cwdInput = started.cwd ?? (attach !== null ? cwdInput : '');
      // When the working directory changes, clear the sandbox display and wait for the reread. If the Sandbox button stayed up
      // with the previous directory's state, pressing it would rewrite the new directory's settings
      if (processCwd !== cwdInput) sandbox = null;
      processCwd = cwdInput;
      setTitle(started.cwd);
      const asking = askPermissions ? ' (asks for permissions)' : '';
      const where = started.cwd ? ` in ${started.cwd}` : '';
      // Remotely, what has launched at this point is only the local ssh / kubectl (connection failures arrive after this)
      if (attach) note(`connecting to the persistent session ${attach.slice(0, 8)} on ${target}`);
      else note(remote ? `connecting to ${target}: ${agent}${where}${persistent ? ' (persistent)' : ''}${asking}` : `${agent} started${where}${asking}`);
      if (exitedId !== id) {
        running = true;
        startedProtocol.start({ cwd: started.cwd });
        if (active) editor?.focus();
      }
      return true;
    } catch (e) {
      abandonOpening();
      note(String(e), 'error');
      return false;
    } finally {
      starting = false;
      launching = false;
      launchedOnce = true;
    }
  }

  // For the tool panes
  let currentProject = $state<string | null>(untrack(() => subagent?.project) ?? null);
  let filesRevision = $state(0);
  $effect(() => {
    // A persistent session stays where it was started, whatever the cwd field had when this tab connected to it
    const cwd = persistent ? reportedCwd || processCwd : processCwd || reportedCwd;
    const context: ToolContext = { cwd: cwd || null, settled: launchedOnce && !starting, project: currentProject, filesRevision, backgroundTasks };
    untrack(() => onToolContext?.(context));
  });

  // The session recorded in a project (the one calling the tool). A call can only come from a session that has started
  function projectSession() {
    const sessionId = session?.sessionId;
    return sessionId ? { agent, sessionId } : null;
  }

  // Reattach to a persistent session whose connection dropped. The screen is rebuilt from the replay of the output so far
  function reconnect() {
    if (!canReconnect || !persistentId) return;
    startSession(null, persistentId);
  }

  // Set the cwd field first so that Restart or resuming a past session launches in that session's directory, then attach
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

  // End this tab's persistent session. The tab stays in the stopped state (Start begins a new one)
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
        // A process stopped with agent_stop gets no agent_exit, so clear it here
        backgroundTasks = [];
        note(`ended the persistent session ${id.slice(0, 8)}`);
      }
    } finally {
      starting = false;
    }
  }

  // End, along with the process, a command that did not stop when interrupted. Relaunch as a continuation of the same session
  async function restartAfterInterrupt(text: string) {
    if (starting) return;
    restartNote = text;
    cwdInput = processCwd;
    await startSession(session?.sessionId || processResume, null, false, true);
  }

  // Screen for moving the session to another target (or another directory). Claude only (the record is read and written in Claude Code's format)
  let moveOpen = $state(false);
  let moveTargets = $state<TargetInfo[]>([]);
  let moveTarget = $state('');
  let moveCwd = $state('');
  let moving = $state(false);
  let moveError = $state('');
  // Session that can be moved. A resumed session that has not been sent anything gets no init event and session stays empty
  // Project tabs work with the records on their target, so they are not moved either.
  // Persistent sessions are not moved (copying the record leaves the agent running on the target where it was)
  const movableSessionId = $derived(agent === 'claude' && !persistent && !project && !subagent ? session?.sessionId || processResume : null);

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

  // Write the record to the destination, then have the page replace the tab (this tab's process stops on replacement).
  // The source record is not deleted, so this tab stays usable if it fails
  async function moveSession() {
    const sessionId = movableSessionId;
    // Also do not move while waiting for attachments to send (sending). The send, once done waiting, would reach the original process after the copy
    // Also do not move while pasted / dropped images are being imported (pendingBatches). The marker, once imported, would go into the tab that disappears after the copy
    // Also do not move while the sandbox is being toggled (sandboxChanging). The toggle's relaunch would not happen during the move and would be lost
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
      // Keep the unfinished draft (including the input tabs behind) and the unsent queued instructions below the destination's input box
      // (so they are not lost when the tab is replaced)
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

  // Interrupt the turn in the middle of a response. The process is not stopped; it returns to a state where messages can be sent again
  async function interrupt() {
    if (!busy || stopping || !protocol) return;
    stopping = true;
    turnStopped = true;
    // We stop in order to slip in the next instruction, so do not start sending what was queued before at the end of the turn
    holdQueue('stop');
    const id = processId;
    const turn = turnSerial;
    const current = protocol;
    const sameTurn = () => id === processId && current === protocol && turn === turnSerial && busy;
    // Decline pending permission prompts (so the agent does not keep waiting for an answer and never handle the interrupt)
    // Fix the targets to those at the time of pressing, and check after each decline that the turn has not changed
    // (if the next turn starts during an await, its permission prompts would be declined too)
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
        turnStopped = false;
        note('Could not stop the response', 'error');
      }
      return;
    }
    // Restore so it can be pressed again when the end of the turn never arrives
    if (stopTimer) clearTimeout(stopTimer);
    stopTimer = setTimeout(() => {
      stopTimer = null;
      if (!sameTurn() || !stopping) return;
      stopping = false;
      note('The agent has not stopped yet. Press Stop again, or Restart to end the process.', 'error');
    }, INTERRUPT_TIMEOUT_MS);
  }

  // Clear the waiting-for-stop state so Stop can be pressed again
  function endStopping() {
    stopping = false;
    if (stopTimer) {
      clearTimeout(stopTimer);
      stopTimer = null;
    }
  }

  $effect(() => {
    // When the turn ends (whether it was interrupted or ended before that), clear the waiting-for-stop state
    if (!busy) {
      endStopping();
      // A turn the agent starts by itself afterwards is not the stopped one
      turnStopped = false;
    }
  });

  // The sandbox setting can also change outside Claude Code (e.g. /sandbox in a terminal), so reread it at each milestone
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

  // Enable / disable the sandbox (Sandbox in the header and /sandbox on / off). A running claude does not necessarily pick up the setting change,
  // so relaunch as a continuation of the same session (if there is no conversation yet, relaunch as a new session)
  async function changeSandbox(enabled: boolean) {
    // When refusing, hold the queue (do not send instructions queued on the assumption that the sandbox was toggled, without toggling it)
    const refuse = (text: string) => {
      note(text, 'error');
      holdQueue('sandbox');
    };
    if (remote) return refuse('The sandbox setting can only be changed on the local target');
    // /sandbox on / off can be sent even mid-response. Relaunching would stop the running turn, so refuse
    if (starting || busy || sandboxChanging || moving) return refuse('Wait until the response finishes to change the sandbox');
    // Relaunching also cuts off Remote Control. A turn started from another device does not make us busy, so this may stop it
    if (remoteControl) return refuse('Disconnect Remote Control (/remote-control off) before changing the sandbox');
    sandboxChanging = true;
    try {
      // The displayed value may stay stale after an outside tool rewrote it, so reread before deciding it is "already so"
      const current = await invoke<boolean | null>('claude_sandbox_status', { target, cwd: processCwd || null });
      if (current === enabled) {
        sandboxRead++;
        sandbox = current;
        note(`The sandbox is already ${enabled ? 'enabled' : 'disabled'}`);
        return;
      }
      await invoke('claude_sandbox_set', { target, cwd: processCwd || null, enabled });
      // Apply it without waiting for the reread after the relaunch (so /sandbox on / off in the meantime is not refused as "already so" based on the old value)
      sandboxRead++;
      sandbox = enabled;
      cwdInput = processCwd;
      // When it did not relaunch, do not send the instructions queued on the assumption that the sandbox was toggled
      if (!(await startSession(session?.sessionId || processResume, null, false, true))) holdQueue('sandbox');
    } catch (e) {
      // Also when it could not be written, do not send instructions queued on the assumption that it was toggled
      refuse(String(e));
    } finally {
      sandboxChanging = false;
    }
  }

  $effect(() => {
    // Reread when brought to the front and when a response ends
    if (active && !busy && running) refreshSandbox();
  });

  // Even if the cwd field was rewritten after fetching the list, resume in the directory the list was fetched from
  // (in another directory, the chosen session's record cannot be found)
  function resumeSession(sessionId: string) {
    if (starting) return;
    cwdInput = processCwd;
    startSession(sessionId);
  }

  // From the list of projects. The latest session of a project can be one of the other agent
  async function resumeProjectSession(chosen: RowSession, of: string | null) {
    if (starting) return;
    if (chosen.agent !== agent) {
      const wasBusy = busy;
      const problem = await onOpenSession?.(chosen, () => {
        // An image still being saved, or a turn started meanwhile, would be lost with this tab
        if (sending || pendingBatches > 0 || (busy && !wasBusy)) return null;
        // The queued instructions go along with the draft, as in Move…
        return [draftText(), ...queue.map(({ text }) => text)].map((text) => text.trim()).filter(Boolean).join('\n\n');
      });
      if (problem) note(problem);
      return;
    }
    currentProject = of;
    resumeSession(chosen.sessionId);
  }

  // Number of the request waiting for the /resume list. Advanced when another message is sent during the wait, which invalidates the old request
  let sessionPickerRequest = 0;

  // /resume: show the list of past sessions, even in the middle of a conversation.
  // focusFilter means it was sent directly from the input box. Move focus to the filter field so the user can filter right away
  // (not moved when sent from the queue; the user may be in the middle of typing the next instruction)
  async function openSessionPicker(focusFilter: boolean) {
    const id = processId;
    const request = ++sessionPickerRequest;
    sessionPickerLoading = true;
    await Promise.all([loadPastSessions(id), ...(project ? [loadProjects(id)] : [])]);
    // If we relaunched or another message was sent while waiting for the list, do not open the list afterwards
    if (id !== processId || request !== sessionPickerRequest) return;
    sessionPickerLoading = false;
    if (pastSessions.length === 0 && projectList.length === 0) {
      note('No previous sessions in this directory');
      return;
    }
    sessionPickerOpen = true;
    scrollToBottom(true);
    // If the user started typing the next instruction while waiting for the list, do not steal that input
    if (!focusFilter || input.trim()) return;
    await tick();
    if (!active || id !== processId || request !== sessionPickerRequest) return;
    // If the user moved to Settings or a sub-terminal while waiting for the list, do not steal focus from there
    // (this tab stays in front, so active cannot tell)
    const focusedElement = document.activeElement;
    if (focusedElement && focusedElement !== document.body && !rootElement?.contains(focusedElement)) return;
    sessionPicker?.focusFilter();
  }

  function closeSessionPicker() {
    sessionPickerOpen = false;
    sessionPickerLoading = false;
    sessionPickerRequest++;
  }

  // When a model is chosen in the ⋮ menu. With agents that can switch while running, switch on the spot
  // (with agents that cannot, and before launch, it is used on the next launch).
  // Does not wait for ready. Writes are serialized, so even if changed while the past conversation is being laid out, it arrives before the next message
  // The model switch request currently being sent. Move waits for the write before copying the record.
  // We cannot always wait for the result to enter the record, so the chosen model is also passed to the destination tab and launched with --model
  let modelChange: Promise<void> = Promise.resolve();

  function changeModel(value: string) {
    // Switching while the record is being moved would leave the result out of the copied record (the menu items cannot be pressed either)
    if (moving) return;
    model = value;
    if (running) modelChange = protocol?.setModel?.(model).catch(() => {}) ?? Promise.resolve();
  }

  async function send() {
    // Do not advance the conversation while the record is being moved (it would be left out of the copied record and the tab would be replaced by the destination's)
    if (moving) return;
    // State at the time of pressing. Even if the response ends or Stop is pressed while waiting for attachments, handle it with the intent at the time of pressing (queue it if mid-response;
    // keep it held if it was written before Stop)
    const pressedBusy = busy;
    const pressedHold = holdSerial;
    // If a command (/plan etc.) or a sandbox toggle was in progress at the time of pressing, queue it even if that finishes while waiting for attachments
    // (keep it held if it failed)
    const pressedCommand = commandsRunning > 0 || sandboxChanging;
    // If an attachment is in progress, send after its marker is inserted (so the marker is not left behind after sending without the image).
    // The next attachment may arrive while waiting, so wait until there are none. Meanwhile close the input box so typed text does not mix into the current send
    if (pendingBatches > 0) {
      sending = true;
      try {
        while (pendingBatches > 0) await attachmentQueue;
      } finally {
        sending = false;
      }
    }
    const text = (editor?.getValue() ?? '').trim();
    // While relaunching (e.g. Codex restarting after a stop), do not send, since it would write to the process being ended
    if (!text || !running || !ready || starting || !protocol) return;
    // Sending a command name cut off leaves the completion popup open, and it reopens with every candidate when the input box is cleared
    editor.completer?.detach();
    editor.setValue('', -1);
    // App-side commands (/remote-control etc.) do not wait for the agent's response, so run them immediately instead of queueing
    if (matchesCommand(text, protocol.hostCommands ?? [])) {
      await dispatch(text, true);
      return;
    }
    // While an answer is open, the agent is in the middle of a turn even when it is not busy (a turn it began by itself)
    const waiting = pressedBusy || pressedCommand || busy || sandboxChanging || commandsRunning > 0 || waitingForInput;
    // When Stop was pressed after it was submitted, it was written before Stop, so it is held like the others
    const heldMeanwhile = pressedHold !== holdSerial;
    const choosing = isResumeCommand(text);
    // A message of the user is the signal to go on with what was held, and without choosing a session
    if (!heldMeanwhile && !choosing) {
      releaseBehind(queue);
      closeSessionPicker();
    }
    // While waiting for a response, queue it. Also queue it behind what is not sent yet and was never held, which a direct send would overtake.
    // Sending while the sandbox setting is being written would have the turn stopped by the relaunch after the write, so queue it
    if (waiting || heldMeanwhile || (hasEarlier(queue) && !choosing)) addQueued(queue, createQueued(text, heldMeanwhile ? lastHold : null));
    else await dispatch(text, true);
  }

  // Send the user's message (directly from the input box, or the head of the queue). typed means it was sent directly from the input box
  async function dispatch(text: string, typed = false) {
    if (!protocol) return;
    if (isResumeCommand(text)) {
      // The queue waits while the list is shown (choosingSession). If a session is chosen, startSession holds what was queued for this one
      await openSessionPicker(typed);
      return;
    }
    // The protocol lays out commands and results as command items (making them user items would split a turn in the middle of a response)
    if (protocol.runCommand && matchesCommand(text, protocol.hostCommands ?? [])) {
      startFollowing();
      const id = processId;
      commandsRunning++;
      try {
        const result = await protocol.runCommand(text);
        // If it failed, do not auto-send the instructions queued while waiting (Resume sends them)
        if (result && !result.ok && id === processId) holdQueue('command');
      } finally {
        if (id === processId) commandsRunning--;
      }
      return;
    }
    closeSessionPicker();
    turnSerial++;
    turnStopped = false;
    busy = true;
    persistentFresh = false;
    // Keep the user's own message and its response visible
    startFollowing();
    push({ kind: 'user', text });
    turnOpen = true;
    onTurnStart?.();
    await protocol.send(text);
  }

  const queuePause = $derived(pauseOf({ running, starting, ready, responded, moving, waitingForInput, choosingSession, busy: busy || sandboxChanging || commandsRunning > 0 }));
  // When the agent can accept input, send the oldest message that is not held. Sending makes it busy, so the next one goes after the response ends
  $effect(() => {
    if (queuePause || !hasSendable(queue)) return;
    // While a sent message waits for its image (sending), what it goes before is not sent
    const text = takeNext(queue, sending);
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
    resumeQueued(queue);
    closeSessionPicker();
  }

  // suggestion: the rule to save along with an allow (only from the button that shows it in full)
  async function respondPermission(item: PermissionItem, decision: PermissionDecision, suggestion?: PermissionSuggestion) {
    if (item.decision || !protocol) return;
    item.decision = decision;
    await protocol.respondPermission(item, decision, suggestion);
  }

  // Answer a question. If answers is null, decline without answering
  async function answerQuestion(item: QuestionItem, answers: Record<string, string> | null) {
    if (item.decision || !protocol?.answerQuestion) return;
    item.decision = answers ? 'answered' : 'declined';
    item.answers = answers ?? {};
    await protocol.answerQuestion(item, answers);
  }

  // Time to wait for the end of the turn after requesting a stop
  const INTERRUPT_TIMEOUT_MS = 10_000;

  // Escape sequences such as terminal coloring (contained in Codex logs)
  const ANSI_ESCAPE = /\u001b\[[0-9;?]*[ -/]*[@-~]/g;

  async function setupEditor() {
    const ace = await import('ace-builds');
    await import('ace-builds/src-noconflict/mode-markdown');
    await import('ace-builds/src-noconflict/theme-monokai');
    await import('ace-builds/src-noconflict/keybinding-vscode');
    await import('ace-builds/src-noconflict/ext-language_tools');

    // If the tab was closed while waiting for the import, do not create an editor nobody will destroy
    if (destroyed) return;
    editor = ace.edit(editorElement);
    editor.setReadOnly(!running);
    editor.setTheme('ace/theme/monokai');
    editor.session.setMode('ace/mode/markdown');
    editor.setKeyboardHandler('ace/keyboard/vscode');
    editor.session.setUseWrapMode(true);
    // Typing / at the start of a line shows slash command candidates. This is the only completion (no word completion for Markdown)
    const slashCompleter = {
      // By default / : - are word separators, so the characters used to filter candidates (the partly typed command name) get cut off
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
    // Add padding after the end for the height of the input tabs (CYBERNEURA-DEV-1486) overlaid at the bottom right.
    // When scrolled to the end, and when the text fits in the input box, the last line is not hidden by the row of tabs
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
    // It sometimes does not reach ACE's commands, so catch it on the DOM side as well (same as the main page)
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
          // Esc that cancels IME composition must not stop the response
          !event.isComposing &&
          event.keyCode !== 229
        ) {
          // Esc while completion candidates are open is used to close the candidates.
          // When the find bar is open, handleWindowEscape closes the find
          event.preventDefault();
          event.stopPropagation();
          interrupt();
        }
      },
      true,
    );
  }

  $effect(() => {
    // editor is not $state, so read running first to register it as a dependency
    // (with editor?.setReadOnly(!running), running is not read while there is no editor, and the effect never reruns)
    const readOnly = !running || sending || moving;
    editor?.setReadOnly(readOnly);
  });

  // While split, the Tab key can enter this tab (the cwd field and the like) and bring it to the front; leave the focus inside alone then
  $effect(() => {
    if (active && !rootElement?.contains(document.activeElement)) editor?.focus();
  });

  // The scrolling stops at the first line of a long reply, so a permission prompt or question after it can be below the screen.
  // It is not scrolled to (that would skip the reply), but a button says that it is there
  const firstUnanswered = $derived(items.findIndex(isUnanswered));
  let waitingBelow = $state(false);
  $effect(() => {
    void firstUnanswered;
    const card = logElement.querySelector('[data-waiting]');
    waitingBelow = false;
    // jsdom has no IntersectionObserver
    if (!card || typeof IntersectionObserver === 'undefined') return;
    const observer = new IntersectionObserver(
      (entries) => {
        const { isIntersecting, boundingClientRect, rootBounds } = entries[entries.length - 1];
        // rootBounds is empty while the tab is hidden
        waitingBelow = !isIntersecting && rootBounds !== null && boundingClientRect.top >= rootBounds.bottom;
      },
      // A sliver of the card at the edge is easy to miss
      { root: logElement, rootMargin: '0px 0px -24px 0px' },
    );
    observer.observe(card);
    return () => observer.disconnect();
  });

  function showWaiting() {
    const card = logElement.querySelector('[data-waiting]');
    if (card) logElement.scrollTo({ top: scrollTopOf(card) });
  }

  // Answering a permission prompt brings the working indicator back to the end of the conversation. In a long conversation it goes off screen, so scroll it into view
  $effect(() => {
    if (showActivity) scrollToBottom();
  });

  // Attachments are processed one at a time in order (so the order does not swap when pasting / dropping in quick succession). send waits for this to be empty
  let attachmentQueue: Promise<void> = Promise.resolve();
  // The insertion point is remembered with an ACE anchor so it does not shift if text is typed while waiting for the save. If the next paste / drop arrives
  // while the previous attachment is still in progress, use the same anchor (a separate one would stay at the same position and the later one would go in front)
  let pendingAnchor: any = null;
  // $state because it is also used to decide whether Move is allowed
  let pendingBatches = $state(0);

  // Insert everything from one paste / drop together. text returns the text to insert (a marker, or the path as is).
  // Advance the anchor past each inserted item (the anchor stays to the left of inserted text, so without advancing the order would be reversed).
  // Failures become notes and processing moves on to the next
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
          // If the cursor is still at the insertion point, move it past the inserted text
          if (cursor.row === position.row && cursor.column === position.column) editor.moveCursorToPosition(end);
        } catch (e) {
          note(`Could not attach ${label}: ${e}`, 'error');
        }
      }
      if (--pendingBatches === 0) {
        anchor.detach();
        pendingAnchor = null;
      }
      // If the user moved to another tab while waiting, do not let the input box behind steal focus
      if (active) editor.focus();
    };
    attachmentQueue = attachmentQueue.then(batch, batch);
  }

  // The recent part of the conversation, passed for the tab name and summary
  export function summaryText(): string {
    return chatSummaryText(items);
  }

  // A message from the app (a sub-agent's report, or an instruction of the main session). It goes through the queue, so the user sees it before it is sent.
  // It is sent also after the user stopped this agent, going past what was held then. hold: it waits until the user resumes the queue
  export function enqueue(text: string, options: { hold?: boolean } = {}) {
    addQueued(queue, createQueued(text, options.hold ? 'reopened' : null, true));
  }

  // Stops the turn for the main session, and drops what it had not sent yet
  // Returns whether a turn was going
  export async function stopTurn(): Promise<boolean> {
    queue = [];
    const stopped = busy;
    await interrupt();
    return stopped;
  }

  // Whether a response is in progress (the tab name and summary are made after the response ends)
  export function isBusy(): boolean {
    return busy;
  }

  // Session ID of the current conversation (to remember tab names and summaries per session). Right after a resumed launch,
  // init does not arrive until the first message, so it is the ID resumed from. null for a new session that has not been sent anything
  export function sessionKey(): string | null {
    return session?.sessionId || processResume || null;
  }

  // State for reopening the same tab on the next launch (tab-state.ts). cwd is the cwd field (the same launch as Restart).
  // resume is only for sessions whose record is known to be on disk: the current session if a user message was sent in this launch,
  // otherwise the session it was resumed from (Claude Code does not write the record until the first message,
  // so --resume with the ID of a session nothing was sent to fails to launch). Persistent sessions are reattached with attach
  export function snapshot(): { cwd: string; resume: string | null; attach: string | null; model: string; draft: string } {
    const attach = persistent && persistentId && !persistentEnded ? persistentId : null;
    const resume = attach ? null : (items.some((item) => item.kind === 'user') && session ? session.sessionId : processResume);
    return { cwd: cwdInput, resume, attach, model, draft: draftText() };
  }

  // Current text of the input box. Until the input box (ACE) exists, return the text passed when opening (so that even if a save runs in the meantime,
  // a reopened draft or a draft restored from a closed tab is not written as "empty").
  // When there are several input tabs, the tabs with text joined by blank lines (the text of tabs behind is included in the confirmation before closing and in the record)
  export function draftText(): string {
    return editor ? inputTabsDraft(inputTabs, input) : (presetMessage ?? '');
  }

  // Whether the input tab can be switched. Not while attachment markers are being inserted (the ACE anchor points into the current text),
  // while waiting for attachments to send, or while the record is being moved
  const inputTabsLocked = $derived(pendingBatches > 0 || sending || moving);

  function showInputTab(next: InputTabs & { text: string }) {
    // If staying on the current tab (the front tab's number was pressed, or + has no effect at the limit), touch neither the text nor the undo history
    if (next.active === inputTabs.active && next.slots.length === inputTabs.slots.length) return;
    inputTabs = { slots: next.slots, active: next.active };
    if (!editor) return;
    editor.completer?.detach();
    editor.setValue(next.text, 1);
    // Discard the history on every switch, so undo does not go back to another tab's text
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

  // Return focus to the input box after the confirmation before closing the tab (CloseTabConfirm) is cancelled
  export function focusInput() {
    editor?.focus();
  }

  /** Whether node is part of this tab's contents (while split, decides which pane an element that got the focus belongs to) */
  export function containsNode(node: Node): boolean {
    return rootElement?.contains(node) ?? false;
  }

  // When something that goes into the snapshot changes, have the page schedule a save
  $effect(() => {
    void [input, inputTabs, cwdInput, model, session, processResume, persistentId, persistentEnded, items.length];
    untrack(() => onStateChange?.());
  });

  // Files dropped on the window. Inserted at the cursor in drop order. Images are copied to tmp and become markers,
  // others stay as paths (quoted if they contain spaces). Remote targets cannot read the local tmp, so images also stay as paths
  export function insertPaths(paths: string[]) {
    // Not accepted while the record is being moved (the marker, once imported, would go into this tab, which disappears after the move)
    if (!editor || moving) return;
    if (remote && paths.some(isImagePath)) note('Images are not attached on remote targets (the path was inserted as is)');
    insertInOrder(
      paths.map((path) => ({
        label: path,
        text: !remote && isImagePath(path) ? async () => attachmentMarker(await invoke<string>('import_attachment', { path })) : async () => quotePath(path),
      })),
    );
  }

  /** Puts a file of the target into the message, e.g. from the files pane */
  export function insertPath(path: () => Promise<string>) {
    if (moving) return;
    insertInOrder([{ label: 'the path', text: async () => attachmentMarker(await path()) }]);
  }

  function insertText(text: string) {
    insertInOrder([{ label: text, text: async () => text }]);
  }

  // Pasted images. Caught before ACE receives them as text, placed in tmp, and a marker is inserted
  function handlePaste(event: ClipboardEvent) {
    const files = imageFiles(event.clipboardData);
    if (files.length === 0) return;
    event.preventDefault();
    event.stopPropagation();
    // Like insertPaths, not accepted while the record is being moved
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
          // The data is sent as a raw body (not via base64 in JSON). The format is passed in a header
          return attachmentMarker(await invoke<string>('save_attachment', bytes, { headers: { 'x-extension': extension } }));
        },
      });
    }
    insertInOrder(entries);
  }

  // Find in the conversation (Cmd+F). Matches are painted with the CSS Custom Highlight API, without touching the DOM
  // (even if Markdown rendering or streaming rewrites the DOM, the find side just redoes its work).
  // There is one highlight registration for the whole page, so the front tab overwrites it with its own matches. findOwner is this tab's marker
  const findOwner = {};
  // Ctrl+F on macOS moves the caret, so do not take it
  const isMac = typeof navigator !== 'undefined' && /Mac|iPhone|iPad/.test(navigator.platform);
  let findOpen = $state(false);
  let findQuery = $state('');
  let findCount = $state(0);
  let findTruncated = $state(false);
  // Position of the current match (0-based). -1 when there is no match
  let findIndex = $state(-1);
  let findRanges: Range[] = [];
  let findObserver: MutationObserver | null = null;
  let findScheduled = false;

  function paintFind() {
    paintHighlights(findOwner, findRanges, findRanges[findIndex]);
  }

  // reveal: scroll until the current match is visible. Re-searches following conversation updates do not scroll
  // (so the reading position is not dragged along by the agent's output)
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

  // During streaming the DOM is rewritten in small steps, so search again once, on the next frame
  function scheduleFind() {
    if (findScheduled) return;
    findScheduled = true;
    requestAnimationFrame(() => {
      findScheduled = false;
      // Searching again in a closed tab would register Ranges pointing into the removed conversation DOM again
      if (findOpen && !destroyed) runFind(false);
    });
  }

  async function openFind() {
    if (!findOpen) {
      findOpen = true;
      findObserver = new MutationObserver(scheduleFind);
      // Opening / closing tool items (the open attribute) also changes the searchable text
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

  // Enter / Shift+Enter only in the find field. Esc is handled by handleWindowEscape
  function handleFindKeydown(event: KeyboardEvent) {
    // Do not advance on the Enter that confirms IME composition
    if (event.isComposing || event.keyCode === 229) return;
    if (event.key === 'Enter' && event.target === findInput) {
      event.preventDefault();
      stepFind(event.shiftKey ? -1 : 1);
    }
  }

  // Esc is handled on window (so the find bar can be closed even after focus leaves it by clicking the conversation or input box).
  // It is handled in bubble rather than capture so as not to steal the Esc that the input box's ACE used to close the completion list
  // (ACE stops propagation).
  // If the find bar is open, only close the find (interrupting a response cannot be undone, so it comes second).
  // If it is closed and waiting for a response, Esc pressed over the conversation (outside the input box) interrupts. Esc in the input box is caught by ACE's keydown
  // Keys pressed outside this tab, such as in a terminal opened beside it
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
    // Esc pressed in an input inside the conversation (free text for a question) must not stop the turn
    if (target instanceof Element && target.closest('input, textarea')) return;
    event.preventDefault();
    interrupt();
  }

  // Opened with Cmd+F (Ctrl+F outside macOS); Cmd+G / Cmd+Shift+G go to next / previous.
  // The native menu has no Cmd+F / Cmd+G, so keydown arrives as is.
  // The input box's ACE also uses Cmd+F for its own search, so catch it first in capture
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
    // When brought to the front, restore the highlight, which other tabs overwrote while this one was behind, to its own matches
    if (active && findOpen) paintFind();
  });

  function summarizeInput(name: string, input: Record<string, unknown>, diff: FileDiff[] | null): string {
    if (diff) return diff.map((file) => file.path).join(', ');
    if (typeof input.command === 'string') return input.command;
    const firstQuestion = Array.isArray(input.questions) ? input.questions[0]?.question : undefined;
    if (typeof firstQuestion === 'string') return firstQuestion;
    if (typeof input.file_path === 'string') return input.file_path;
    if (typeof input.pattern === 'string') return input.pattern;
    if (typeof input.description === 'string') return input.description;
    const json = JSON.stringify(input);
    return json.length > 120 ? json.slice(0, 120) + '…' : json;
  }

  // Links in the conversation open in an external app. The copy button for formatted text is also handled here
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
        // A line from the persistent session relay announcing that the agent has exited (agent_exit arrives after this)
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
        abandonOpening();
        const code = event.payload.code;
        const fresh = persistentFresh;
        persistentFresh = false;
        if (!persistent) {
          note(`${agent} exited (code ${code ?? 'unknown'})`, code === 0 ? 'info' : 'error');
        } else if (persistentEnded) {
          note(`the persistent session has ended on ${target}`);
        } else if (code === 3) {
          // The relay script answered that the agent to attach to is not running
          persistentEnded = true;
          note(`the persistent session is no longer running on ${target}`, 'error');
        } else if (fresh && !persistentReached) {
          // It could not launch. If a session was half-created on the target (cut off before the relay emitted live), it is unused, so end it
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
        // If the persistent session merely disconnected, tasks keep running on the target, so keep the last list (reattaching replaces it with the replay)
        if (!persistent || persistentEnded) backgroundTasks = [];
      }),
    );

    if (destroyed) {
      unlisteners.forEach((unlisten) => unlisten());
      return;
    }

    // Queued before the launch, so that a message from enqueue does not overtake it
    const submit = untrack(() => initialSubmit);
    if (submit) queue.push(createQueued(submit));
    // Launch after registering listen (the order that does not miss output right after the process starts)
    await startSession(untrack(() => initialResume) ?? null, untrack(() => (persistent ? initialAttach : undefined)) ?? null);
  });

  onDestroy(() => {
    destroyed = true;
    window.removeEventListener('keydown', handleWindowKeydown, true);
    window.removeEventListener('keydown', handleWindowEscape);
    if (stopTimer) clearTimeout(stopTimer);
    clearInterval(clock);
    findObserver?.disconnect();
    // Even if closed while behind, clear this tab's matches if they are still painted
    clearHighlights(findOwner);
    editor?.destroy();
    unlisteners.forEach((unlisten) => unlisten());
    // It may not be registered yet while waiting for the launch response; in that case startSession stops it after the response
    if (processId) invoke('agent_stop', { id: processId });
    // Persistent sessions keep running on the target even when closed (only the relay is stopped).
    // However, ones that have not been sent anything are ended, since there is no reason to attach to them later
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
      {#if subagent}
        <button
          type="button"
          class="shrink-0 px-1.5 py-0.5 rounded bg-[#2f4f7d] hover:bg-[#3d649c] text-[#eee] disabled:hover:bg-[#2f4f7d]"
          title={mainTab ? `Sub-agent${subagent.readOnly ? ' (read-only)' : ''}. Click to show the main tab "${mainTab.title}"` : 'Sub-agent. Its main tab is closed; reports are kept in the project folder'}
          disabled={!mainTab}
          onclick={() => mainTab && onShowTab?.(mainTab.tabId)}
          data-annotate="subagent-badge"
        >Sub-agent</button>
      {/if}
      {#if project}
        <span class="shrink-0 px-1.5 py-0.5 rounded bg-[#2f4f7d] text-[#eee]" title="Project tab. The agent keeps records of the work in the projects folder" data-annotate="project-badge">Project</span>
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
      <!-- Keep the badge outside the label. Inside, clicking anywhere on the label presses the Sandbox button -->
      <label class="flex items-center gap-1 min-w-0 flex-1">
        <span class="text-[#888]">cwd</span>
        <input
          class="flex-1 min-w-0 bg-[#1e1e1e] border border-[#333] rounded px-2 py-1 text-[#ddd] focus:outline-none focus:border-[#666]"
          bind:value={cwdInput}
          readonly={project}
          placeholder={remote ? `directory on ${target}` : '~/workspace/...'}
          onkeydown={(e) => e.key === 'Enter' && !persistentLive && !project && startSession()}
        />
      </label>
    </div>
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
    <!-- ⋮ menu (summary bar display, model switching, Restart).
         Do not show Start while disconnected (pressing it would end the reattachable persistent session and start a new one) -->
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

  {#if session || usage || rateLimits.length > 0 || contextUsage}
    <!-- The bars keep their size (wrapping in a pane narrower than all of them), and the text on the left is cut off -->
    <div class="flex items-center gap-4 px-3 py-1 shrink-0 bg-[#1a1208] border-b border-[#333] text-[11px] text-[#999] font-mono">
      {#if session}
        <div class="min-w-0 truncate" data-annotate="session-info">
          <span>session {session.sessionId.slice(0, 8)}</span>
          <span class="ms-3">{session.model}</span>
          <span class="ms-3">{session.detail}</span>
        </div>
      {/if}
      <UsageBars {rateLimits} context={contextUsage} text={rateLimits.length > 0 ? null : usage} {now} />
    </div>
  {/if}

  {#if subagents.length > 0 && !subagentsInPane}
    <SubagentBar {subagents} onShow={(tabId) => onShowTab?.(tabId)} />
  {/if}

  <div class="relative flex-1 min-w-0 min-h-0 flex flex-col">
    {#if findOpen}
      <!-- Esc is handled on the whole find bar (so it can be closed even after focus moves to the previous / next buttons) -->
      <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
      <div class="absolute top-2 right-4 z-10 flex items-center gap-1 rounded border border-[#444] bg-[#1e1e1e] px-2 py-1 text-xs shadow-lg" data-annotate="find-bar" role="search" onkeydown={handleFindKeydown}>
        <input
          bind:this={findInput}
          bind:value={findQuery}
          class="w-56 bg-[#141414] border border-[#333] rounded px-2 py-1 text-[#ddd] focus:outline-none focus:border-[#666]"
          placeholder="Find in conversation"
          spellcheck="false"
          oninput={(event) => {
            // Can be called before the bind:value update, so read the input box's value directly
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
        <!-- Avatar of the connection target (CYBERNEURA-DEV-1146). Stays even when the conversation is cleared. If it fails to load, the page removes it along with the tab display -->
        <img src={avatar} alt={target} title={target} class="w-16 h-16 rounded-lg object-cover" referrerpolicy="no-referrer" draggable="false" data-find-ignore />
      {/if}
      {#each items as item, itemIndex}
        {#if item.kind === 'user'}
          <div class="flex justify-end" data-message>
            <Markdown text={item.text} class="max-w-[80%] rounded-lg px-3 py-2 bg-[#3a2a12]" />
          </div>
        {:else if item.kind === 'text'}
          <!-- Button that copies the response as Markdown (CYBERNEURA-DEV-1513). Shown during streaming too (so a response left as streaming because
               the final event never arrived due to a disconnect can still be copied. Copies the text up to the moment of pressing) -->
          <div class="reply-block" data-message data-reply>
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
          {@const diff = editDiff(item.name, item.input)}
          <details class="rounded border border-[#3a3a3a] bg-[#1a1a1a] text-xs">
            <summary class="flex items-start gap-2 px-3 py-1.5 cursor-pointer select-none">
              <span class="shrink-0 max-w-[60%] wrap-anywhere font-semibold text-[#e0b36a]">{item.name}</span>
              <!-- Wrap up to 3 lines if it does not fit on 1 line, and truncate only what goes beyond that -->
              <span class="min-w-0 line-clamp-3 wrap-anywhere font-mono text-[#aaa]">{summarizeInput(item.name, item.input, diff)}</span>
              {#if diff}<DiffCounts files={diff} />{/if}
              <span class="ms-auto shrink-0 {item.result === null ? 'text-[#777]' : item.isError ? 'text-red-400' : 'text-emerald-400'}">
                {item.result === null ? 'running' : item.isError ? 'error' : 'done'}
              </span>
            </summary>
            <div class="border-t border-[#333]">
              <ToolInput input={item.input} {diff} preClass="px-3 py-2 overflow-x-auto text-[#bbb]" />
            </div>
            {#if item.result !== null}
              <div class="code-block">
                <pre class="px-3 py-2 border-t border-[#333] overflow-x-auto max-h-64 {item.isError ? 'text-red-300' : 'text-[#9c9]'}">{item.result}</pre>
                <button type="button" class={COPY_BUTTON_CLASS} title="Copy" aria-label="Copy"></button>
              </div>
            {/if}
          </details>
        {:else if item.kind === 'permission'}
          {@const diff = editDiff(item.toolName, item.input)}
          <div class="rounded border px-3 py-2 text-xs {item.decision ? 'border-[#3a3a3a] bg-[#1a1a1a] text-[#888]' : 'border-amber-500 bg-[#2a1f0a]'}" data-waiting={item.decision ? undefined : ''}>
            <div class="flex items-start gap-2">
              <span class="shrink-0 font-semibold">Permission: {item.toolName}</span>
              <span class="min-w-0 line-clamp-3 wrap-anywhere font-mono text-[#aaa]">{item.description || summarizeInput(item.toolName, item.input, diff)}</span>
              {#if diff}<DiffCounts files={diff} />{/if}
              {#if item.decision}
                <span class="ms-auto shrink-0 {item.decision === 'allow' ? 'text-emerald-400' : item.decision === 'deny' ? 'text-red-400' : 'text-[#888]'}">{item.decision === 'allow' ? 'allowed' : item.decision === 'deny' ? 'denied' : 'cancelled'}</span>
              {:else}
                <div class="ms-auto flex gap-2 shrink-0">
                  <button type="button" class="px-3 py-1 rounded bg-emerald-700 hover:bg-emerald-600 text-white" title="Allow" aria-label="Allow" onclick={() => respondPermission(item, 'allow')}><ChatActionIcon name="confirm" /></button>
                  <button type="button" class="px-3 py-1 rounded bg-[#444] hover:bg-[#555] text-white" title="Deny" aria-label="Deny" onclick={() => respondPermission(item, 'deny')}><ChatActionIcon name="decline" /></button>
                </div>
              {/if}
            </div>
            <div class="mt-2">
              <ToolInput input={item.input} {diff} preClass="overflow-x-auto max-h-48 text-[#bbb]" />
            </div>
            {#if !item.decision}
              {#each item.suggestions ?? [] as suggestion}
                <!-- The rules are shown in full, never shortened: the user allows from now on exactly what is written here.
                     Until ready, a reattached session is still replaying, and the request may turn out to be withdrawn -->
                <button
                  type="button"
                  class="mt-2 block w-full rounded border border-emerald-800 bg-[#14261d] px-3 py-1.5 text-start text-[#cde] enabled:hover:bg-[#1b3629] disabled:opacity-50"
                  title="Allow, and save the rule in .claude/settings.local.json of this repository"
                  onclick={() => respondPermission(item, 'allow', suggestion)}
                  disabled={!ready}
                  data-annotate="allow-remember"
                >Allow, and don't ask again: {#each suggestion.rules as rule, index}{index > 0 ? ', ' : ''}<code class="whitespace-pre-wrap wrap-anywhere text-emerald-300">{ruleText(rule)}</code>{rule.content === undefined ? ' (every use of the tool)' : ''}{/each} (this repository, .claude/settings.local.json)</button>
              {/each}
            {/if}
          </div>
        {:else if item.kind === 'question'}
          <div data-waiting={item.decision ? undefined : ''}>
            <QuestionCard {item} onAnswer={(answers) => answerQuestion(item, answers)} />
          </div>
        {:else if item.kind === 'result'}
          <div class="text-[11px] text-[#777] font-mono">
            {item.summary}{#if item.at !== null && itemIndex === lastResultIndex}<span data-find-ignore title={new Date(item.at).toLocaleString()}>{' · '}{formatElapsed(item.at, now)}</span>{/if}
          </div>
        {:else if item.kind === 'note'}
          <div class="text-xs font-mono wrap-anywhere {item.level === 'error' ? 'text-red-400' : 'text-[#777]'}">{item.text}</div>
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
      {#if showPastSessions && project}
        <ProjectPicker
          bind:this={sessionPicker}
          projects={projectList}
          sessions={pastSessions}
          summaries={sessionSummaries}
          {agent}
          disabled={starting}
          onResume={resumeProjectSession}
          onContinue={(name, title) => {
            currentProject = name;
            insertText(`Continue the project ${name} (${title}).`);
          }}
          onLeave={focusInput}
        />
      {:else if showPastSessions}
        <SessionPicker bind:this={sessionPicker} sessions={pastSessions} summaries={sessionSummaries} disabled={starting} onResume={resumeSession} onLeave={focusInput} />
      {/if}
    </div>
    {#if waitingBelow}
      <button
        type="button"
        class="absolute bottom-2 left-1/2 -translate-x-1/2 z-10 rounded-full border border-amber-500 bg-[#2a1f0a] px-3 py-1 text-xs text-amber-200 shadow-lg hover:bg-[#3d2d10]"
        onclick={showWaiting}
        data-annotate="waiting-below"
      >Waiting for your answer ↓</button>
    {/if}
  </div>

  {#if approvals.length > 0}
    <div class="shrink-0 max-h-[50%] overflow-y-auto">
      {#each approvals as approval (approval.id)}
        <ApprovalCard {approval} onAnswer={(allow) => onAnswerApproval?.(approval.id, allow)} />
      {/each}
    </div>
  {/if}

  {#if queue.length > 0}
    <MessageQueue {queue} pause={queuePause} onEdit={editQueued} onMerge={mergeQueued} onRemove={removeQueued} onResume={resumeQueue} />
  {/if}

  <div class="flex shrink-0 border-t border-[#444]">
    <div class="relative flex-1 min-w-0 h-[100px]">
      <div class="w-full h-full" bind:this={editorElement}></div>
      <!-- Input tabs (CYBERNEURA-DEV-1486). Rarely used, so shown small at the bottom right and normally faint.
           Numbers only when there are 2 or more tabs. An empty tab closes when you leave it -->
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
      <!-- Input is accepted even while waiting for a response; Queue (or Cmd+Enter) adds it to the queue -->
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

  {#if backgroundTasks.length > 0 && !tasksInPane}
    <BackgroundTasks tasks={backgroundTasks} onClose={focusInput} />
  {/if}
</div>

<style>
  .activity {
    color: #c9a56a;
  }

  /* Offset each character in time, lifting it slightly and darkening it */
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
