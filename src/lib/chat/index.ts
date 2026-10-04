import { createClaudeProtocol } from './claude';
import { createCodexProtocol } from './codex';
import type { ChatHost, ChatProtocol, ModelChoice } from './types';

// チャットタブで使えるエージェント
export type ChatAgent = 'claude' | 'codex';

export function createProtocol(agent: ChatAgent, host: ChatHost): ChatProtocol {
  return agent === 'codex' ? createCodexProtocol(host) : createClaudeProtocol(host);
}

// 起動時に選べるモデル。空ならモデルの選択欄を出さない。
// Codex は相手の ~/.codex/config.toml の既定に従う
export function modelChoices(agent: ChatAgent): ModelChoice[] {
  if (agent === 'codex') return [];
  return [
    { value: 'opus', label: 'opus' },
    { value: 'sonnet', label: 'sonnet' },
    { value: 'haiku', label: 'haiku' },
  ];
}
