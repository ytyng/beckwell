// The shape of tab state, and when to save it, so that the tabs open at exit can be reopened on the next launch.
//
// Rust (tab_state.rs) keeps the state in tabs.json, in the same directory as the config file. At the moment of exit the frontend cannot run
// (the WebView is torn down first), so it is written each time the state changes rather than at exit (thinned out by SaveScheduler).
// When reading, drop broken values and tabs whose target was removed from the config, keeping only the ones that can be opened (restorableTabs).
//
// The page (+page.svelte) depends on Tauri and cannot be mounted in vitest, so this file depends on neither Tauri nor the DOM

import { agentChoices, isAgent, isChatAgent, LOCAL_TARGET, projectAvailable, type Agent, type ChatAgent, type TargetInfo } from './tab-spec';
import { TOOL_PANE_IDS, type PaneToggles } from './tool-panes';
import type { SubagentInfo } from './projects/subagents';

function parseSubagent(value: unknown): SubagentInfo | undefined {
  if (!value || typeof value !== 'object') return undefined;
  const { id, target, project, parent, title, cwd, tree, readOnly, running } = value as Record<string, unknown>;
  if (typeof id !== 'number' || typeof project !== 'string' || typeof parent !== 'string' || typeof title !== 'string') return undefined;
  if (typeof cwd !== 'string' || typeof tree !== 'string') return undefined;
  // When unsure, keep it read-only
  return { id, target: typeof target === 'string' && target !== '' ? target : LOCAL_TARGET, project, parent, title, cwd, tree, readOnly: readOnly !== false, running: running === true };
}

export const TAB_STATE_VERSION = 1;

// How long to wait after a change before writing, and how often to write even while it keeps changing
export const SAVE_DELAY_MS = 1_000;
export const SAVE_MAX_WAIT_MS = 5_000;

// The shell of the tab's terminal pane (it runs on while the pane is closed)
export type SavedSide = { cwd: string | null };

export type SavedLauncherTab = { kind: 'launcher' };
// For a local tab, cwd is the directory the shell is currently in; for a remote one, it is what was given when it was opened. draft is the input area's draft.
// autoTitle / summary are the tab name and summary set by the LLM. userTitle is the tab name set by the user (CYBERNEURA-DEV-1512),
// and userSummary is the summary the user gave with --summary on the command line
export type SavedTerminalTab = { kind: 'terminal'; target: string; agent: Agent; cwd?: string; draft?: string; autoTitle?: string; userTitle?: string; summary?: string; userSummary?: string; side?: SavedSide; panes?: PaneToggles };
// resume is the ID of the session to continue (only when its record is known to be on disk). persistent marks a persistent-session tab,
// and attach is the ID of the persistent session to reattach to
export type SavedChatTab = {
  kind: 'chat';
  target: string;
  agent: ChatAgent;
  cwd?: string;
  resume?: string;
  persistent?: boolean;
  // Ask for permissions even on a target with skipPermissions
  askPermissions?: boolean;
  attach?: string;
  // The main session of a project tab
  project?: boolean;
  // A sub-agent of a project tab
  subagent?: SubagentInfo;
  model?: string;
  draft?: string;
  // A per-tab ID used to pair with open in the draft record (chat/drafts.ts)
  draftId?: string;
  autoTitle?: string;
  userTitle?: string;
  summary?: string;
  userSummary?: string;
  side?: SavedSide;
  // The tool panes the user opened or closed in this tab
  panes?: PaneToggles;
};
export type SavedTab = SavedLauncherTab | SavedTerminalTab | SavedChatTab;

// active is the position of the front tab (an index into tabs). null if there are no tabs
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

// Before there were tool panes, a saved side meant an open terminal
function parsePanes(tab: Record<string, unknown>): PaneToggles | undefined {
  if (!tab.panes || typeof tab.panes !== 'object') return parseSide(tab.side) && { terminal: true };
  const saved = tab.panes as Record<string, unknown>;
  const known = TOOL_PANE_IDS.flatMap((id) => (typeof saved[id] === 'boolean' ? [[id, saved[id]]] : []));
  return known.length > 0 ? Object.fromEntries(known) : undefined;
}

function parseTab(value: unknown): SavedTab | null {
  if (!value || typeof value !== 'object') return null;
  const tab = value as Record<string, unknown>;
  if (tab.kind === 'launcher') return { kind: 'launcher' };
  if (typeof tab.target !== 'string' || tab.target === '') return null;
  if (tab.kind === 'terminal') {
    // pi was removed in 0.58.0 (CYBERNEURA-DEV-1573). Its terminal tabs are reopened as a bare shell so that the input area's draft is not lost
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
      panes: parsePanes(tab),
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
      askPermissions: tab.askPermissions === true ? true : undefined,
      attach: optionalString(tab.attach),
      project: tab.project === true ? true : undefined,
      subagent: parseSubagent(tab.subagent),
      model: optionalString(tab.model),
      draft: optionalString(tab.draft),
      draftId: optionalString(tab.draftId),
      autoTitle: optionalString(tab.autoTitle),
      userTitle: optionalString(tab.userTitle),
      summary: optionalString(tab.summary),
      userSummary: optionalString(tab.userSummary),
      side: parseSide(tab.side),
      panes: parsePanes(tab),
    };
  }
  return null;
}

// Read the saved string. null if it is missing, broken or an unknown version. Tabs that cannot be read are skipped (the active position moves back by that many)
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

// Keep only the tabs that can be opened with the current config. Drop tabs whose target was removed from the config, and tabs for agents that can no longer be used on that target
// (moving them to local would start, locally, a continuation of a session from another target). Persistent sessions only work on ssh targets,
// so on anything else they become normal tabs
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
  if (tab.kind === 'chat' && tab.project && !projectAvailable('chat', tab.agent, target)) return { ...tab, project: undefined };
  return tab;
}

// Whether there are tabs that cannot be opened without the target config (targets in config.yaml). On a launch that cannot read the config, these cannot be opened and
// disappear (terminal tabs are removed when they fail to start), so the page does not write tabs.json during that time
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

// Thin out saves. Each schedule waits delayMs again, but once maxWaitMs has passed since the first schedule, it writes without waiting
// (so it still writes now and then while terminal output keeps coming). save is called after the previous save has finished
export class SaveScheduler {
  private timer: unknown = undefined;
  // When the wait started. null while not waiting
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

  // Write right now without waiting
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
