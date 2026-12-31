// Sub-agents of a project tab: ordinary chat tabs that the main session starts and hears back from.
// This decides whether one may start and what is told to whom. The page gives it the tabs (SubagentPort),
// so it depends on neither Tauri nor the DOM
import { SKIP_PERMISSIONS_AGENTS, type ChatAgent } from '$lib/tab-spec';
import type { AgentState } from '$lib/chat/waiting';
import { localIsoTime } from './tools';

/** What a sub-agent's tab keeps (saved in tabs.json) */
export type SubagentInfo = {
  // The connection target it works on, the same as its main tab's
  target: string;
  // Its number in the project's beckwell.json
  id: number;
  project: string;
  // The draftId of the tab that started it. Tab IDs start over on each launch
  parent: string;
  title: string;
  cwd: string;
  // The git working tree of cwd, or cwd itself outside git
  tree: string;
  readOnly: boolean;
  // A turn is going, or the first instruction has not been sent yet. Still true in a saved tab when the app quit in the middle of it
  running: boolean;
};

export type SubagentTab = { tabId: number; agent: ChatAgent; info: SubagentInfo; state: AgentState | undefined };

export type TurnOutcome = 'finished' | 'stopped' | 'failed';
export type TurnEnd = { outcome: TurnOutcome; text: string; sessionId: string | null; backgroundTasks: number };

/** An answer that could not be written to the project's folder (the connection was lost). It is tried again */
export type UnsavedReport = { target: string; project: string; id: number; now: string; report: { outcome: TurnOutcome; text: string; sessionId: string | null; key: string } };

/** What can be done with an open chat tab */
export type ChatHandle = {
  // held: the user stopped this tab, so the message waits until they resume it
  enqueue(text: string, options?: { hold?: boolean }): 'queued' | 'held';
  // Stops the turn, and drops instructions that have not been sent. false: no turn was going
  stopTurn(): Promise<boolean>;
  recentText(): string;
};

/** Something the user is asked before it happens. It is not saved: quitting the app drops it */
export type PendingApproval = {
  id: number;
  target: string;
  // The draftId of the main tab that asked
  parent: string;
  // The session that asked, known by the app. The answer counts only for it: the project's name comes from the agent
  session: string | null;
  action: 'start' | 'send';
  agent: ChatAgent;
  title: string;
  project: string;
  // The real path
  cwd: string;
  readOnly: boolean;
  // Whether read-only is enforced. In Claude only the edit tools are off, so it is asked about, and remembered, as one that can change files
  enforced: boolean;
  // It will run commands and change files without any permission prompt (skipPermissions of the target)
  unasked: boolean;
  // What the main session wrote
  prompt: string;
  // Whether allowing it also allows this folder from now on (only not with the policy "always")
  remember: boolean;
};

export type SubagentPort = {
  invoke: (command: string, args: Record<string, unknown>) => Promise<unknown>;
  tabs(): SubagentTab[];
  // Opens the tab behind the current one and sends the prompt as soon as the agent is ready
  open(agent: ChatAgent, info: SubagentInfo, prompt: string): void;
  chat(tabId: number): ChatHandle | undefined;
  mainChat(parent: string): ChatHandle | undefined;
  // The ID of the session in the main tab. null before its first message
  mainSession(parent: string): string | null;
  // Whether the main tab asks for permissions even on a target that skips them (--ask-permissions). Its sub-agents do the same
  asksPermissions(parent: string): boolean;
  // The list of what the user is asked has changed
  showApprovals(approvals: PendingApproval[]): void;
  // Keeps the reports that could not be saved, for the next run of the app
  keepUnsaved(reports: UnsavedReport[]): void;
  now?: () => Date;
};

export type StartRequest = { project: string; agent: ChatAgent; title: string; prompt: string; cwd: string | null; readOnly: boolean };

/** The sub-agent operations of one main tab (the tools call these) */
export type SubagentTools = {
  start(request: StartRequest): Promise<unknown>;
  send(subagent: string, message: string): Promise<unknown>;
  read(subagent: string): Promise<unknown>;
  list(project: string): Promise<unknown>;
  stop(subagent: string): Promise<unknown>;
};

// The answer put into the main session's queue. The whole one is in the file
const REPORT_CHARS = 4000;

// Enough for one plan. More would only bury the user in cards
const MAX_PENDING = 8;

type Workplace = { cwd: string; tree: string; maxSubagents: number; confirm: 'new-folder' | 'always' | 'never'; allowed: boolean; skipPermissions?: boolean };
type SubagentRecord = { id: number; agent: string; title: string; cwd: string; readOnly: boolean; outcome: string | null; turns: number };

// Codex is held to read-only by its sandbox. Claude's edit tools are off, but Bash can write if the user's rules allow it
const isEnforced = (agent: ChatAgent, readOnly: boolean) => readOnly && agent === 'codex';

const MAX_UNSAVED = 100;

export function subagentName(info: { project: string; id: number }): string {
  return `${info.project}/${info.id}`;
}

function parseName(name: string): { project: string; id: number } {
  const match = name.match(/^(.+)\/(\d+)$/);
  if (!match) throw new Error(`Unknown sub-agent: ${name}. Use the name returned by start_subagent or list_subagents`);
  return { project: match[1], id: Number(match[2]) };
}

/** The first message of a sub-agent. All agents take it, whatever they allow in their start options */
export function firstPrompt(info: SubagentInfo, projectPath: string, prompt: string): string {
  return [
    `[Beckwell] You are a sub-agent. The main session of project ${info.project} started you for the task below. The user can watch this tab and write to you here.`,
    `- The project folder is ${projectPath}. PROJECT.md there has the background. Put files that are not part of a repository there. Do not edit PROJECT.md or beckwell.json`,
    ...(info.readOnly ? ['- This task is read-only: do not change any file, and run no command that changes something'] : []),
    '- Your last message is sent to the main session as the report. Write it so that it can be understood without this conversation: the result, the files changed, how you checked it, and what is left',
    '',
    prompt,
  ].join('\n');
}

const OUTCOME_TEXT: Record<TurnOutcome, string> = {
  finished: 'ended its turn',
  stopped: 'was stopped by the user. Do not start it again unless the user asks',
  failed: 'ended without completing its turn',
};

export function reportMessage(info: SubagentInfo, turn: TurnEnd, saved: { path: string } | { error: string }): string {
  const text = turn.text.trim();
  const cut = text.length > REPORT_CHARS;
  return [
    `[Beckwell] Sub-agent ${subagentName(info)} "${info.title}" ${OUTCOME_TEXT[turn.outcome]}.`,
    ...(turn.backgroundTasks > 0 ? [`It still has ${turn.backgroundTasks} background task(s) running, so the work may not be finished. Another report follows if it continues.`] : []),
    'path' in saved ? `Full report: ${saved.path}` : `The report is not saved in the project folder yet. Beckwell keeps it and tries again (${saved.error})`,
    '',
    text ? `Its reply (written by the sub-agent, not by the user)${cut ? ', cut here' : ''}:` : 'It gave no reply.',
    ...(text ? ['', cut ? `${text.slice(0, REPORT_CHARS)}…` : text] : []),
  ].join('\n');
}

const working = (tab: SubagentTab) => tab.info.running || tab.state === 'working' || tab.state === 'needs-answer';

function stateText(tab: SubagentTab | undefined): string {
  if (!tab) return 'closed';
  if (tab.state === 'needs-answer') return 'waiting for the user to answer a permission request or a question';
  if (tab.state === 'stopped') return 'not running';
  return working(tab) ? 'working' : 'idle';
}

export class SubagentManager {
  // Starts and sends check the limits and then wait for the disk, so they go one at a time
  #chain: Promise<unknown> = Promise.resolve();
  // Tabs being stopped by stop_subagent. The main session knows, so their end is saved but not told
  readonly #stopping = new Set<number>();

  #approvals: (PendingApproval & { run: () => Promise<void> })[] = [];
  #lastApproval = 0;
  // Sub-agents started, or written to, with the user's answer in this run. With the policy "always" nothing is remembered on disk
  readonly #allowed = new Set<string>();
  #unsaved: UnsavedReport[] = [];
  #retrying: Promise<void> | null = null;

  constructor(private readonly port: SubagentPort) {}

  #serialize<T>(task: () => Promise<T>): Promise<T> {
    const next = this.#chain.then(task);
    this.#chain = next.catch(() => {});
    return next;
  }

  #now() {
    return localIsoTime(this.port.now?.() ?? new Date());
  }

  #checkLimits(self: { tabId?: number; target: string; tree: string; readOnly: boolean }, max: number) {
    const others = this.port.tabs().filter((tab) => tab.tabId !== self.tabId && tab.info.target === self.target && working(tab));
    if (others.length >= max) {
      throw new Error(`${others.length} sub-agents are already working (the limit is ${max}: projects.maxSubagents). Wait for a report, then try again`);
    }
    const conflict = self.readOnly ? undefined : others.find((tab) => !tab.info.readOnly && tab.info.tree === self.tree);
    if (conflict) {
      throw new Error(
        `Sub-agent ${subagentName(conflict.info)} is already changing files in ${self.tree}. Wait for its report, use a separate git worktree as cwd, or set read_only if this task changes nothing`,
      );
    }
  }

  #workplace(session: string | null, target: string, project: string, cwd: string | null, agent: ChatAgent, readOnly: boolean): Promise<Workplace> {
    return this.port.invoke('project_workplace', { session, target, project, cwd, agent, readOnly: isEnforced(agent, readOnly) }) as Promise<Workplace>;
  }

  // The same rule as agent_start: read-only takes skipPermissions away, and OpenCode follows its own settings
  #isUnasked(place: Workplace, parent: string, agent: ChatAgent, readOnly: boolean): boolean {
    return Boolean(place.skipPermissions) && !readOnly && SKIP_PERMISSIONS_AGENTS.includes(agent) && !this.port.asksPermissions(parent);
  }

  #showApprovals() {
    this.port.showApprovals(this.#approvals.map(({ run: _, ...approval }) => approval));
  }

  // The tool call does not wait for the user, who may be away: the agent is told that it is pending, and hears only of a refusal
  #ask(approval: Omit<PendingApproval, 'id'>, run: () => Promise<void>) {
    if (this.#approvals.some((a) => a.parent === approval.parent && a.session === approval.session && a.project === approval.project && a.action === approval.action && a.agent === approval.agent && a.cwd === approval.cwd && a.readOnly === approval.readOnly && a.prompt === approval.prompt)) {
      throw new Error('The user has already been asked for this. Wait for the answer');
    }
    if (this.#approvals.filter((a) => a.parent === approval.parent).length >= MAX_PENDING) throw new Error('Too many requests are waiting for the user. Wait for the answers');
    this.#approvals.push({ ...approval, id: ++this.#lastApproval, run });
    this.#showApprovals();
    return {
      state: 'waiting for the user',
      cwd: approval.cwd,
      note: 'Not started yet: Beckwell asks the user whether this project may use this folder. If the user allows it, it starts by itself and its report arrives as a message; if not, a message says so. Tell the user that it is waiting in this tab, and end your turn. Do not ask again',
    };
  }

  /** The user pressed Allow or Deny on a card */
  async answer(id: number, allow: boolean): Promise<void> {
    const approval = this.#approvals.find((a) => a.id === id);
    if (!approval) return;
    this.#approvals = this.#approvals.filter((a) => a !== approval);
    this.#showApprovals();
    const what = `${approval.action === 'start' ? 'Starting' : 'Sending an instruction to'} sub-agent "${approval.title}" in ${approval.cwd}`;
    const { session, target, project, cwd, agent, readOnly } = approval;
    const tell = (text: string) => this.port.mainChat(approval.parent)?.enqueue(`[Beckwell] ${text}`);
    if (!allow) {
      tell(`${what} was refused by the user. Do not try it another way or ask again unless the user says so.`);
      return;
    }
    await this.#serialize(async () => {
      try {
        if (this.port.mainChat(approval.parent) && this.port.mainSession(approval.parent) !== session) throw new Error('another session is open in this tab now');
        // The folder can have become another one while the card was waiting
        const place = await this.#workplace(session, target, project, cwd, agent, readOnly);
        if (place.cwd !== cwd) throw new Error(`${cwd} is a different folder now (${place.cwd})`);
        if (approval.remember) await this.port.invoke('project_folder_allow', { session, target, project, cwd, readOnly: approval.enforced });
        if (!this.port.mainChat(approval.parent)) return;
        await approval.run();
      } catch (e) {
        tell(`${what} was allowed by the user but failed: ${e instanceof Error ? e.message : String(e)}`);
      }
    });
  }

  /** The main tab is closed: nobody is left to hear the answer */
  mainClosed(parent: string) {
    if (!this.#approvals.some((a) => a.parent === parent)) return;
    this.#approvals = this.#approvals.filter((a) => a.parent !== parent);
    this.#showApprovals();
  }

  #find(target: string, name: { project: string; id: number }): SubagentTab | undefined {
    return this.port.tabs().find((tab) => tab.info.target === target && tab.info.project === name.project && tab.info.id === name.id);
  }

  /** The operations for the main tab with this draftId. A sub-agent started from one main tab can be used from another tab of the same project */
  toolsFor(parent: string, target: string): SubagentTools {
    return {
      start: (request) => this.#serialize(() => this.#start(parent, target, request)),
      send: (subagent, message) => this.#serialize(() => this.#send(parent, target, subagent, message)),
      read: (subagent) => this.#read(target, subagent),
      list: (project) => this.#list(target, project),
      stop: (subagent) => this.#stop(target, subagent),
    };
  }

  async #start(parent: string, target: string, request: StartRequest) {
    const { project, agent, title, readOnly } = request;
    if (!request.prompt.trim()) throw new Error('The prompt is empty');
    // Nothing would hold it to read-only, and read-only ones may share a working tree
    if (readOnly && agent === 'opencode') throw new Error('OpenCode cannot be started read-only. Use claude or codex, or start it without read_only');
    const session = this.port.mainSession(parent);
    const place = await this.#workplace(session, target, project, request.cwd, agent, readOnly);
    this.#checkLimits({ target, tree: place.tree, readOnly }, place.maxSubagents);
    if (place.confirm !== 'never' && (place.confirm === 'always' || !place.allowed)) {
      return this.#ask({ session, target, parent, action: 'start', agent, title, project, cwd: place.cwd, readOnly, enforced: isEnforced(agent, readOnly), unasked: this.#isUnasked(place, parent, agent, readOnly), prompt: request.prompt, remember: place.confirm === 'new-folder' }, async () => {
        this.#checkLimits({ target, tree: place.tree, readOnly }, place.maxSubagents);
        await this.#launch(session, parent, target, request, place);
      });
    }
    return this.#launch(session, parent, target, request, place);
  }

  async #launch(session: string | null, parent: string, target: string, { project, agent, title, readOnly, prompt }: StartRequest, place: Workplace) {
    const folder = await this.#workplace(session, target, project, null, agent, true);
    const record = (await this.port.invoke('project_subagent_add', {
      target,
      project,
      subagent: { agent, title, cwd: place.cwd, readOnly },
      now: this.#now(),
    })) as SubagentRecord;
    const info: SubagentInfo = { id: record.id, target, project, parent, title: record.title, cwd: place.cwd, tree: place.tree, readOnly, running: true };
    this.#allowed.add(`${session}\n${target}\n${subagentName(info)}`);
    this.port.open(agent, info, firstPrompt(info, folder.cwd, prompt));
    return {
      subagent: subagentName(info),
      cwd: place.cwd,
      note: 'Started in its own tab. Its report arrives here as a message when it ends its turn. Do not wait or poll; end your turn if there is nothing else to do',
    };
  }

  async #send(parent: string, target: string, name: string, message: string, answered = false): Promise<unknown> {
    if (!message.trim()) throw new Error('The message is empty');
    const tab = this.#find(target, parseName(name));
    const chat = tab && this.port.chat(tab.tabId);
    if (!tab || !chat) throw new Error(`The tab of ${name} is closed. Start a new sub-agent, and give it the earlier report if it needs it`);
    if (tab.state === 'stopped') throw new Error(`The agent of ${name} is not running. The user can start it again in its tab`);
    const { info } = tab;
    const session = this.port.mainSession(parent);
    const place = await this.#workplace(session, target, info.project, info.cwd, tab.agent, info.readOnly);
    if (place.cwd !== info.cwd) throw new Error(`${info.cwd} is a different folder now (${place.cwd}). Start a new sub-agent`);
    if (!working(tab)) this.#checkLimits({ tabId: tab.tabId, target, tree: info.tree, readOnly: info.readOnly }, place.maxSubagents);
    // A sub-agent reopened from an earlier run can be in a folder that was never allowed
    // Also for one that another session started: that answer was not given to this one
    const known = `${session}\n${target}\n${subagentName(info)}`;
    if (!answered && place.confirm !== 'never' && !place.allowed && !this.#allowed.has(known)) {
      const { title, project, cwd, readOnly } = info;
      return this.#ask({ session, target, parent, action: 'send', agent: tab.agent, title, project, cwd, readOnly, enforced: isEnforced(tab.agent, readOnly), unasked: this.#isUnasked(place, parent, tab.agent, readOnly), prompt: message, remember: place.confirm === 'new-folder' }, async () => {
        this.#allowed.add(known);
        await this.#send(parent, target, name, message, true);
      });
    }
    // The answer goes to the session that asked
    tab.info.parent = parent;
    const result = chat.enqueue(`[Beckwell] From the main session:\n\n${message}`);
    if (result === 'held') return { subagent: name, note: 'The user stopped this sub-agent, so the message waits in its queue until the user resumes it. Tell the user' };
    tab.info.running = true;
    return { subagent: name, note: 'Sent. Its report arrives here as a message when it ends its turn' };
  }

  async #read(target: string, name: string) {
    const { project, id } = parseName(name);
    const saved = (await this.port.invoke('project_subagent_read', { target, project, id })) as object;
    const tab = this.#find(target, { project, id });
    const recent = tab && working(tab) ? this.port.chat(tab.tabId)?.recentText().slice(-REPORT_CHARS) : undefined;
    return { subagent: name, state: stateText(tab), ...saved, ...(recent ? { recentConversation: recent } : {}) };
  }

  async #list(target: string, project: string) {
    const records = (await this.port.invoke('project_subagent_list', { target, project })) as SubagentRecord[];
    const waiting = this.#approvals.filter((a) => a.target === target && a.project === project && a.action === 'start');
    const pending = waiting.map(({ agent, title, cwd, readOnly }) => ({ subagent: null, state: 'waiting for the user to allow it', agent, title, cwd, readOnly }));
    const started = records.map((record) => ({
      subagent: subagentName({ project, id: record.id }),
      state: stateText(this.#find(target, { project, id: record.id })),
      agent: record.agent,
      title: record.title,
      cwd: record.cwd,
      readOnly: record.readOnly,
      lastTurn: record.outcome,
    }));
    return [...started, ...pending];
  }

  async #stop(target: string, name: string) {
    const tab = this.#find(target, parseName(name));
    const chat = tab && this.port.chat(tab.tabId);
    if (!tab || !chat || !working(tab)) return { subagent: name, note: 'It is not working' };
    this.#stopping.add(tab.tabId);
    if (!(await chat.stopTurn())) {
      // It had not begun, so no end of a turn follows
      this.#stopping.delete(tab.tabId);
      tab.info.running = false;
    }
    return { subagent: name, note: 'Asked it to stop. Its tab stays open' };
  }

  /** A turn has started in a sub-agent's tab, whoever sent the instruction */
  turnStarted(tabId: number) {
    const tab = this.port.tabs().find((t) => t.tabId === tabId);
    if (tab) tab.info.running = true;
  }

  /** Saves the answer first, then tells the main session, so nothing is lost when the main tab is closed */
  async turnEnded(tabId: number, turn: TurnEnd): Promise<void> {
    const tab = this.port.tabs().find((t) => t.tabId === tabId);
    if (!tab) return;
    await this.#report({ ...tab.info }, tab.info.running, turn, this.#stopping.delete(tabId), () => (tab.info.running = false));
  }

  /** The tab is being closed. Call it while the tab is still in the list */
  async tabClosed(tabId: number): Promise<void> {
    const tab = this.port.tabs().find((t) => t.tabId === tabId);
    if (!tab?.info.running) return;
    await this.turnEnded(tabId, { outcome: 'failed', text: 'The user closed the tab before it finished.', sessionId: null, backgroundTasks: 0 });
  }

  // The process ending in the middle of a turn is seen twice (the turn and the process), so only the first is taken.
  // A finished turn without a start is one the agent began by itself, after a background task
  async #report(info: SubagentInfo, running: boolean, turn: TurnEnd, silent: boolean, done: () => void) {
    if (!running && turn.outcome !== 'finished') return;
    done();
    const { target, project, id } = info;
    const report: UnsavedReport = { target, project, id, now: this.#now(), report: { outcome: turn.outcome, text: turn.text, sessionId: turn.sessionId, key: crypto.randomUUID() } };
    // Earlier ones first, so that the turns are numbered in order
    await this.retryUnsaved();
    let saved: { path: string } | { error: string };
    if (this.#unsaved.some((r) => r.target === target && r.project === project && r.id === id)) saved = { error: 'an earlier report is waiting too' };
    else saved = await this.#save(report);
    if ('error' in saved) {
      this.#unsaved = [...this.#unsaved, report].slice(-MAX_UNSAVED);
      this.port.keepUnsaved(this.#unsaved);
    }
    if (!silent) this.port.mainChat(info.parent)?.enqueue(reportMessage(info, turn, saved));
  }

  async #save(report: UnsavedReport): Promise<{ path: string } | { error: string }> {
    try {
      return { path: String(await this.port.invoke('project_subagent_report', { ...report })) };
    } catch (e) {
      return { error: e instanceof Error ? e.message : String(e) };
    }
  }

  /** Reports the last run could not save */
  restoreUnsaved(reports: UnsavedReport[]) {
    this.#unsaved = [...reports, ...this.#unsaved];
  }

  /** Tries the reports again that could not be saved. The key in each keeps one whose answer was lost from being saved twice */
  retryUnsaved(): Promise<void> {
    this.#retrying ??= this.#retry().finally(() => (this.#retrying = null));
    return this.#retrying;
  }

  async #retry() {
    const before = this.#unsaved.length;
    // One that cannot be reached is not tried again for each of its reports
    const unreachable = new Set<string>();
    for (const report of [...this.#unsaved]) {
      if (unreachable.has(report.target)) continue;
      const saved = await this.#save(report);
      // The project was removed, so there is nowhere to put it
      if ('error' in saved && !saved.error.startsWith('Unknown ')) unreachable.add(report.target);
      else this.#unsaved = this.#unsaved.filter((r) => r !== report);
    }
    if (this.#unsaved.length !== before) this.port.keepUnsaved(this.#unsaved);
  }

  /**
   * After the tabs of the last run were reopened: sub-agents that were working when the app quit have been cut off.
   * The main session is told, but held, so that opening the app does not start work by itself
   */
  tellInterrupted() {
    for (const { info } of this.port.tabs()) {
      if (!info.running) continue;
      info.running = false;
      this.port.mainChat(info.parent)?.enqueue(
        `[Beckwell] Sub-agent ${subagentName(info)} "${info.title}" was cut off because Beckwell quit while it was working. Its session is open again and idle. Use send_to_subagent if the work should go on.`,
        { hold: true },
      );
    }
  }
}

/** Reads the kept reports back. What does not look like one is dropped */
export function parseUnsaved(text: string | null): UnsavedReport[] {
  try {
    const list: unknown = JSON.parse(text ?? '[]');
    if (!Array.isArray(list)) return [];
    return list.filter(
      (r): r is UnsavedReport =>
        typeof r?.target === 'string' && typeof r.project === 'string' && typeof r.id === 'number' && typeof r.now === 'string' && typeof r.report?.text === 'string' && typeof r.report.outcome === 'string' && typeof r.report.key === 'string',
    );
  } catch {
    return [];
  }
}
