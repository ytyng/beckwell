// Sub-agents of a project tab: ordinary chat tabs that the main session starts and hears back from.
// This decides whether one may start and what is told to whom. The page gives it the tabs (SubagentPort),
// so it depends on neither Tauri nor the DOM
import type { ChatAgent } from '$lib/tab-spec';
import type { AgentState } from '$lib/chat/waiting';
import { localIsoTime } from './tools';

/** What a sub-agent's tab keeps (saved in tabs.json) */
export type SubagentInfo = {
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
  // The draftId of the main tab that asked
  parent: string;
  action: 'start' | 'send';
  agent: ChatAgent;
  title: string;
  project: string;
  // The real path
  cwd: string;
  readOnly: boolean;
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
  // The list of what the user is asked has changed
  showApprovals(approvals: PendingApproval[]): void;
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

type Workplace = { cwd: string; tree: string; maxSubagents: number; confirm: 'new-folder' | 'always' | 'never'; allowed: boolean };
type SubagentRecord = { id: number; agent: string; title: string; cwd: string; readOnly: boolean; outcome: string | null; turns: number };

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
    'path' in saved ? `Full report: ${saved.path}` : `The report could not be saved: ${saved.error}`,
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

  constructor(private readonly port: SubagentPort) {}

  #serialize<T>(task: () => Promise<T>): Promise<T> {
    const next = this.#chain.then(task);
    this.#chain = next.catch(() => {});
    return next;
  }

  #now() {
    return localIsoTime(this.port.now?.() ?? new Date());
  }

  #checkLimits(self: { tabId?: number; tree: string; readOnly: boolean }, max: number) {
    const others = this.port.tabs().filter((tab) => tab.tabId !== self.tabId && working(tab));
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

  #workplace(project: string, cwd: string | null, readOnly: boolean): Promise<Workplace> {
    return this.port.invoke('project_workplace', { project, cwd, readOnly }) as Promise<Workplace>;
  }

  #showApprovals() {
    this.port.showApprovals(this.#approvals.map(({ run: _, ...approval }) => approval));
  }

  // The tool call does not wait for the user, who may be away: the agent is told that it is pending, and hears only of a refusal
  #ask(approval: Omit<PendingApproval, 'id'>, run: () => Promise<void>) {
    if (this.#approvals.some((a) => a.parent === approval.parent && a.action === approval.action && a.cwd === approval.cwd && a.prompt === approval.prompt)) {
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
    const tell = (text: string) => this.port.mainChat(approval.parent)?.enqueue(`[Beckwell] ${text}`);
    if (!allow) {
      tell(`${what} was refused by the user. Do not try it another way or ask again unless the user says so.`);
      return;
    }
    await this.#serialize(async () => {
      try {
        // The folder can have become another one while the card was waiting
        const place = await this.#workplace(approval.project, approval.cwd, approval.readOnly);
        if (place.cwd !== approval.cwd) throw new Error(`${approval.cwd} is a different folder now (${place.cwd})`);
        await this.port.invoke('project_folder_allow', { project: approval.project, cwd: approval.cwd, readOnly: approval.readOnly });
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

  #find(name: { project: string; id: number }): SubagentTab | undefined {
    return this.port.tabs().find((tab) => tab.info.project === name.project && tab.info.id === name.id);
  }

  /** The operations for the main tab with this draftId. A sub-agent started from one main tab can be used from another tab of the same project */
  toolsFor(parent: string): SubagentTools {
    return {
      start: (request) => this.#serialize(() => this.#start(parent, request)),
      send: (subagent, message) => this.#serialize(() => this.#send(parent, subagent, message)),
      read: (subagent) => this.#read(subagent),
      list: (project) => this.#list(project),
      stop: (subagent) => this.#stop(subagent),
    };
  }

  async #start(parent: string, request: StartRequest) {
    const { project, agent, title, readOnly } = request;
    if (!request.prompt.trim()) throw new Error('The prompt is empty');
    // Nothing would hold it to read-only, and read-only ones may share a working tree
    if (readOnly && agent === 'opencode') throw new Error('OpenCode cannot be started read-only. Use claude or codex, or start it without read_only');
    const place = await this.#workplace(project, request.cwd, readOnly);
    this.#checkLimits({ tree: place.tree, readOnly }, place.maxSubagents);
    if (place.confirm !== 'never' && (place.confirm === 'always' || !place.allowed)) {
      return this.#ask({ parent, action: 'start', agent, title, project, cwd: place.cwd, readOnly, prompt: request.prompt, remember: place.confirm === 'new-folder' }, async () => {
        this.#checkLimits({ tree: place.tree, readOnly }, place.maxSubagents);
        await this.#launch(parent, request, place);
      });
    }
    return this.#launch(parent, request, place);
  }

  async #launch(parent: string, { project, agent, title, readOnly, prompt }: StartRequest, place: Workplace) {
    const folder = await this.#workplace(project, null, true);
    const record = (await this.port.invoke('project_subagent_add', {
      project,
      subagent: { agent, title, cwd: place.cwd, readOnly },
      now: this.#now(),
    })) as SubagentRecord;
    const info: SubagentInfo = { id: record.id, project, parent, title: record.title, cwd: place.cwd, tree: place.tree, readOnly, running: true };
    this.port.open(agent, info, firstPrompt(info, folder.cwd, prompt));
    return {
      subagent: subagentName(info),
      cwd: place.cwd,
      note: 'Started in its own tab. Its report arrives here as a message when it ends its turn. Do not wait or poll; end your turn if there is nothing else to do',
    };
  }

  async #send(parent: string, name: string, message: string) {
    if (!message.trim()) throw new Error('The message is empty');
    const tab = this.#find(parseName(name));
    const chat = tab && this.port.chat(tab.tabId);
    if (!tab || !chat) throw new Error(`The tab of ${name} is closed. Start a new sub-agent, and give it the earlier report if it needs it`);
    if (tab.state === 'stopped') throw new Error(`The agent of ${name} is not running. The user can start it again in its tab`);
    const { info } = tab;
    const place = await this.#workplace(info.project, info.cwd, info.readOnly);
    if (place.cwd !== info.cwd) throw new Error(`${info.cwd} is a different folder now (${place.cwd}). Start a new sub-agent`);
    if (!working(tab)) this.#checkLimits({ tabId: tab.tabId, tree: info.tree, readOnly: info.readOnly }, place.maxSubagents);
    // A sub-agent reopened from an earlier run can be in a folder that was never allowed
    if (place.confirm !== 'never' && !place.allowed) {
      return this.#ask({ parent, action: 'send', agent: tab.agent, title: info.title, project: info.project, cwd: info.cwd, readOnly: info.readOnly, prompt: message, remember: true }, async () => {
        await this.#send(parent, name, message);
      });
    }
    // The answer goes to the session that asked
    tab.info.parent = parent;
    const result = chat.enqueue(`[Beckwell] From the main session:\n\n${message}`);
    if (result === 'held') return { subagent: name, note: 'The user stopped this sub-agent, so the message waits in its queue until the user resumes it. Tell the user' };
    tab.info.running = true;
    return { subagent: name, note: 'Sent. Its report arrives here as a message when it ends its turn' };
  }

  async #read(name: string) {
    const { project, id } = parseName(name);
    const saved = (await this.port.invoke('project_subagent_read', { project, id })) as object;
    const tab = this.#find({ project, id });
    const recent = tab && working(tab) ? this.port.chat(tab.tabId)?.recentText().slice(-REPORT_CHARS) : undefined;
    return { subagent: name, state: stateText(tab), ...saved, ...(recent ? { recentConversation: recent } : {}) };
  }

  async #list(project: string) {
    const records = (await this.port.invoke('project_subagent_list', { project })) as SubagentRecord[];
    const waiting = this.#approvals.filter((a) => a.project === project && a.action === 'start');
    const pending = waiting.map(({ agent, title, cwd, readOnly }) => ({ subagent: null, state: 'waiting for the user to allow it', agent, title, cwd, readOnly }));
    const started = records.map((record) => ({
      subagent: subagentName({ project, id: record.id }),
      state: stateText(this.#find({ project, id: record.id })),
      agent: record.agent,
      title: record.title,
      cwd: record.cwd,
      readOnly: record.readOnly,
      lastTurn: record.outcome,
    }));
    return [...started, ...pending];
  }

  async #stop(name: string) {
    const tab = this.#find(parseName(name));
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
    let saved: { path: string } | { error: string };
    try {
      const path = await this.port.invoke('project_subagent_report', {
        project: info.project,
        id: info.id,
        report: { outcome: turn.outcome, text: turn.text, sessionId: turn.sessionId },
        now: this.#now(),
      });
      saved = { path: String(path) };
    } catch (e) {
      saved = { error: String(e) };
    }
    if (!silent) this.port.mainChat(info.parent)?.enqueue(reportMessage(info, turn, saved));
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
