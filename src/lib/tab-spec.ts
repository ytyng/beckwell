// 新規タブで選ぶ 3 つの軸: 接続先 / 画面 / 起動するもの
export type TabMode = 'chat' | 'terminal';
// チャットタブでも起動できるエージェント
export type ChatAgent = 'claude' | 'codex' | 'opencode' | 'pi' | 'aider';
// shell はターミナル専用 (エージェントを起動せず、素のシェルを開く)
export type Agent = ChatAgent | 'shell';
export const CHAT_AGENTS: ChatAgent[] = ['claude', 'codex', 'opencode', 'pi', 'aider'];
export const ALL_AGENTS: Agent[] = [...CHAT_AGENTS, 'shell'];
// 接続先の skipPermissions が効くエージェント (OpenCode は自分の設定に従い、pi には権限の確認が無い。
// aider は --yes-always で起動する)
export const SKIP_PERMISSIONS_AGENTS: Agent[] = ['claude', 'codex', 'aider'];

export function isChatAgent(value: unknown): value is ChatAgent {
  return CHAT_AGENTS.includes(value as ChatAgent);
}

export function isAgent(value: unknown): value is Agent {
  return ALL_AGENTS.includes(value as Agent);
}
// persistent は永続セッション (接続先で切り離して動かし、回線が切れても続きから繋ぎ直せる)。
// コマンドラインと startupTab からは指定できないので省略できる
export type TabSpec = { target: string; mode: TabMode; agent: Agent; persistent?: boolean };
// agents はその接続先で使えるエージェント (config.yaml の targets[].agents。省略時は全て)。
// skipPermissions は権限確認を飛ばして起動する接続先 (targets[].skipPermissions。ローカルは常に false)
export type TargetInfo = { name: string; kind: 'local' | 'ssh' | 'kubernetes'; agents: Agent[]; skipPermissions: boolean };

export const LOCAL_TARGET = 'local';
export const DEFAULT_TAB_SPEC: TabSpec = { target: LOCAL_TARGET, mode: 'chat', agent: 'claude' };

export const MODE_LABELS: Record<TabMode, string> = { chat: 'Chat', terminal: 'Terminal' };
export const AGENT_LABELS: Record<Agent, string> = { claude: 'Claude', codex: 'Codex', opencode: 'OpenCode', pi: 'pi', aider: 'Aider', shell: 'Shell' };

// その画面と接続先で選べるもの。disabled は一覧には出すが選べないもので、reason がその理由
export function agentChoices(mode: TabMode, target?: TargetInfo): { agent: Agent; disabled: boolean; reason: string }[] {
  return ALL_AGENTS.map((agent) => {
    if (agent === 'shell') {
      // チャットタブは JSON でやりとりするので、素のシェルは開けない
      return { agent, disabled: mode === 'chat', reason: mode === 'chat' ? 'Terminal mode only' : '' };
    }
    const available = !target || target.agents.includes(agent);
    return { agent, disabled: !available, reason: available ? '' : `Not available on ${target?.name}` };
  });
}

// 永続セッションを選べる組み合わせ。中継は ssh の接続先の sh で動かし、再生の解釈は Claude の stream-json に合わせてある
export function persistentAvailable(mode: TabMode, agent: Agent, target?: TargetInfo): boolean {
  return mode === 'chat' && agent === 'claude' && target?.kind === 'ssh';
}

// 選べない組み合わせ (設定から消えた接続先、その画面や接続先で選べないエージェント) を、選べるものに寄せる
export function normalizeTabSpec(spec: TabSpec, targets: TargetInfo[]): TabSpec {
  const target = targets.find((t) => t.name === spec.target) ?? targets.find((t) => t.name === LOCAL_TARGET);
  const choices = agentChoices(spec.mode, target).filter((c) => !c.disabled);
  const agent = choices.some((c) => c.agent === spec.agent) ? spec.agent : (choices[0]?.agent ?? 'claude');
  const persistent = Boolean(spec.persistent) && persistentAvailable(spec.mode, agent, target);
  return { target: target?.name ?? LOCAL_TARGET, mode: spec.mode, agent, persistent };
}

const STORAGE_KEY = 'beckwell:last-tab-spec';

export function loadLastTabSpec(): TabSpec {
  try {
    const stored = JSON.parse(localStorage.getItem(STORAGE_KEY) ?? 'null');
    if (
      stored &&
      typeof stored.target === 'string' &&
      (stored.mode === 'chat' || stored.mode === 'terminal') &&
      isAgent(stored.agent)
    ) {
      return { target: stored.target, mode: stored.mode, agent: stored.agent, persistent: stored.persistent === true };
    }
  } catch {
    // 壊れた値は既定値で上書きされる
  }
  return { ...DEFAULT_TAB_SPEC };
}

export function saveLastTabSpec(spec: TabSpec) {
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(spec));
  } catch {
    // 保存できなくても、次回の初期値が既定値に戻るだけ
  }
}
