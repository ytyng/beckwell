// The 3 axes chosen for a new tab: target / view / what to launch
export type TabMode = 'chat' | 'terminal';
// Agents that can also be launched in a chat tab
export type ChatAgent = 'claude' | 'codex' | 'opencode';
// shell is terminal-only (no agent is launched; a bare shell is opened)
export type Agent = ChatAgent | 'shell';
export const CHAT_AGENTS: ChatAgent[] = ['claude', 'codex', 'opencode'];
export const ALL_AGENTS: Agent[] = [...CHAT_AGENTS, 'shell'];
// Agents for which the target's skipPermissions takes effect (OpenCode follows its own settings)
export const SKIP_PERMISSIONS_AGENTS: Agent[] = ['claude', 'codex'];

export function isChatAgent(value: unknown): value is ChatAgent {
  return CHAT_AGENTS.includes(value as ChatAgent);
}

export function isAgent(value: unknown): value is Agent {
  return ALL_AGENTS.includes(value as Agent);
}
// persistent means a persistent session (it runs detached on the target and can be reattached from where it was even if the connection drops).
// project means the main session of a project tab (src/lib/projects/): it runs in the projects root with the app's tools.
// Neither can be given from the command line, and startupTab has only project, so they may be omitted
export type TabSpec = { target: string; mode: TabMode; agent: Agent; persistent?: boolean; project?: boolean };
// agents are the agents usable on that target (targets[].agents in config.yaml; all if omitted).
// skipPermissions marks a target that launches with permission prompts skipped (targets[].skipPermissions; always false for local)
export type TargetInfo = { name: string; kind: 'local' | 'ssh' | 'kubernetes'; agents: Agent[]; skipPermissions: boolean };

export const LOCAL_TARGET = 'local';
export const DEFAULT_TAB_SPEC: TabSpec = { target: LOCAL_TARGET, mode: 'chat', agent: 'claude', project: true };

export const MODE_LABELS: Record<TabMode, string> = { chat: 'Chat', terminal: 'Terminal' };
export const AGENT_LABELS: Record<Agent, string> = { claude: 'Claude', codex: 'Codex', opencode: 'OpenCode', shell: 'Shell' };

// What can be chosen for that view and target. disabled means shown in the list but not selectable, and reason is why
export function agentChoices(mode: TabMode, target?: TargetInfo): { agent: Agent; disabled: boolean; reason: string }[] {
  return ALL_AGENTS.map((agent) => {
    if (agent === 'shell') {
      // Chat tabs talk in JSON, so a bare shell cannot be opened
      return { agent, disabled: mode === 'chat', reason: mode === 'chat' ? 'Terminal mode only' : '' };
    }
    const available = !target || target.agents.includes(agent);
    return { agent, disabled: !available, reason: available ? '' : `Not available on ${target?.name}` };
  });
}

// Combinations where a persistent session can be chosen. The relay runs in sh on an ssh target, and playback is interpreted to match Claude's stream-json
export function persistentAvailable(mode: TabMode, agent: Agent, target?: TargetInfo): boolean {
  return mode === 'chat' && agent === 'claude' && target?.kind === 'ssh';
}

// Why a project tab cannot be chosen; '' when it can. The records are on the target's disk, and OpenCode (ACP) has no way to call the app's tools
export function projectUnavailable(mode: TabMode, agent: Agent, target?: TargetInfo): string {
  if (mode !== 'chat' || (agent !== 'claude' && agent !== 'codex')) return 'Chat with Claude or Codex only';
  if (target?.kind === 'kubernetes') return 'Not on Kubernetes targets: the records would be lost with the pod';
  return target ? '' : 'Unknown target';
}

export function projectAvailable(mode: TabMode, agent: Agent, target?: TargetInfo): boolean {
  return projectUnavailable(mode, agent, target) === '';
}

// Move combinations that cannot be chosen (a target removed from the config, an agent not selectable for that view or target) to ones that can
export function normalizeTabSpec(spec: TabSpec, targets: TargetInfo[]): TabSpec {
  const target = targets.find((t) => t.name === spec.target) ?? targets.find((t) => t.name === LOCAL_TARGET);
  const choices = agentChoices(spec.mode, target).filter((c) => !c.disabled);
  const agent = choices.some((c) => c.agent === spec.agent) ? spec.agent : (choices[0]?.agent ?? 'claude');
  const persistent = Boolean(spec.persistent) && persistentAvailable(spec.mode, agent, target);
  const project = Boolean(spec.project) && projectAvailable(spec.mode, agent, target);
  return { target: target?.name ?? LOCAL_TARGET, mode: spec.mode, agent, persistent, ...(project ? { project } : {}) };
}

const STORAGE_KEY = 'beckwell:last-tab-spec';

// The session kind is not remembered: every new tab starts as a project tab, so that one Normal or Persistent does not turn the default off
export function loadLastTabSpec(): TabSpec {
  try {
    const stored = JSON.parse(localStorage.getItem(STORAGE_KEY) ?? 'null');
    if (
      stored &&
      typeof stored.target === 'string' &&
      (stored.mode === 'chat' || stored.mode === 'terminal') &&
      isAgent(stored.agent)
    ) {
      return { target: stored.target, mode: stored.mode, agent: stored.agent, project: true };
    }
  } catch {
    // A broken value is overwritten with the default
  }
  return { ...DEFAULT_TAB_SPEC };
}

export function saveLastTabSpec(spec: TabSpec) {
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(spec));
  } catch {
    // Even if it cannot be saved, the next initial value just goes back to the default
  }
}
