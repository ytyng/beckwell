import { createClaudeProtocol } from './claude';
import { createCodexProtocol } from './codex';
import type { ChatHost, ChatProtocol, ModelChoice, ProtocolOptions } from './types';

// チャットタブで使えるエージェント
export type ChatAgent = 'claude' | 'codex';

export function createProtocol(agent: ChatAgent, host: ChatHost, options: ProtocolOptions): ChatProtocol {
  return agent === 'codex' ? createCodexProtocol(host, options) : createClaudeProtocol(host, options);
}

// 起動時に選べるモデル。空ならモデルの選択欄を出さない。
// Claude は、起動後にエージェントが報告した一覧 (ChatHost.setModels) で置き換わる。
// Codex は相手の ~/.codex/config.toml の既定に従う
export function modelChoices(agent: ChatAgent): ModelChoice[] {
  if (agent === 'codex') return [];
  return [
    { value: 'opus', label: 'opus' },
    { value: 'sonnet', label: 'sonnet' },
    { value: 'haiku', label: 'haiku' },
  ];
}

// セッションの更新時刻を「どれだけ前か」で表す (now も秒)
export function formatAge(updatedAt: number, now: number): string {
  const seconds = Math.max(0, now - updatedAt);
  if (seconds < 3600) return `${Math.max(1, Math.round(seconds / 60))}m ago`;
  if (seconds < 86400) return `${Math.round(seconds / 3600)}h ago`;
  return `${Math.round(seconds / 86400)}d ago`;
}
