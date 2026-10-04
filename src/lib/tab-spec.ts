// 新規タブで選ぶ 3 つの軸: 接続先 / 画面 / 起動するもの
export type TabMode = 'chat' | 'terminal';
// shell はターミナル専用 (エージェントを起動せず、素のシェルを開く)
export type Agent = 'claude' | 'codex' | 'shell';
export type TabSpec = { target: string; mode: TabMode; agent: Agent };
export type TargetInfo = { name: string; kind: 'local' | 'ssh' | 'kubernetes' };

export const LOCAL_TARGET = 'local';
export const DEFAULT_TAB_SPEC: TabSpec = { target: LOCAL_TARGET, mode: 'chat', agent: 'claude' };

export const MODE_LABELS: Record<TabMode, string> = { chat: 'Chat', terminal: 'Terminal' };
export const AGENT_LABELS: Record<Agent, string> = { claude: 'Claude', codex: 'Codex', shell: 'Shell' };

// その画面で選べるもの。disabled は一覧には出すが選べないもの
export function agentChoices(mode: TabMode): { agent: Agent; disabled: boolean }[] {
  if (mode === 'chat') {
    return [
      { agent: 'claude', disabled: false },
      { agent: 'codex', disabled: false },
      // チャットタブは JSON でやりとりするので、素のシェルは開けない
      { agent: 'shell', disabled: true },
    ];
  }
  return [
    { agent: 'claude', disabled: false },
    { agent: 'codex', disabled: false },
    { agent: 'shell', disabled: false },
  ];
}

// 選べない組み合わせ (設定から消えた接続先、その画面で選べないエージェント) を、選べるものに寄せる
export function normalizeTabSpec(spec: TabSpec, targets: TargetInfo[]): TabSpec {
  const target = targets.some((t) => t.name === spec.target) ? spec.target : LOCAL_TARGET;
  const choices = agentChoices(spec.mode).filter((c) => !c.disabled);
  const agent = choices.some((c) => c.agent === spec.agent) ? spec.agent : choices[0].agent;
  return { target, mode: spec.mode, agent };
}

const STORAGE_KEY = 'cli-agent-chat:last-tab-spec';

export function loadLastTabSpec(): TabSpec {
  try {
    const stored = JSON.parse(localStorage.getItem(STORAGE_KEY) ?? 'null');
    if (
      stored &&
      typeof stored.target === 'string' &&
      (stored.mode === 'chat' || stored.mode === 'terminal') &&
      (stored.agent === 'claude' || stored.agent === 'codex' || stored.agent === 'shell')
    ) {
      return { target: stored.target, mode: stored.mode, agent: stored.agent };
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
