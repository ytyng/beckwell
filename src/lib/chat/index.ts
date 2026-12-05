import { createClaudeProtocol } from '$ai-chat/claude.ts';
import { createCodexProtocol } from '$ai-chat/codex.ts';
import { createAcpProtocol } from '$ai-chat/acp.ts';
import { createPiProtocol } from '$ai-chat/pi.ts';
import { createAiderProtocol } from '$ai-chat/aider.ts';
import type { ChatHost, ChatProtocol, ModelChoice, ProtocolOptions } from '$ai-chat/types.ts';
import type { ChatAgent } from '$lib/tab-spec';

export { formatAge, formatElapsed } from '$ai-chat/format.ts';

export type { ChatAgent };

export function createProtocol(agent: ChatAgent, host: ChatHost, options: ProtocolOptions): ChatProtocol {
  switch (agent) {
    case 'codex':
      return createCodexProtocol(host, options);
    case 'opencode':
      return createAcpProtocol(host, options, { agentName: 'OpenCode' });
    case 'pi':
      return createPiProtocol(host, options);
    case 'aider':
      return createAiderProtocol(host, options);
    default:
      return createClaudeProtocol(host, options);
  }
}

// 起動時に選べるモデル。空ならモデルの選択欄を出さない。
// Claude は、起動後にエージェントが報告した一覧 (ChatHost.setModels) で置き換わる。
// Codex は相手の ~/.codex/config.toml の既定に従う。OpenCode と pi は、起動後に報告された一覧だけを出す。
// Aider は相手の .aider.conf.yml の既定に従う (切り替えは /model)
export function modelChoices(agent: ChatAgent): ModelChoice[] {
  if (agent !== 'claude') return [];
  return [
    { value: 'opus', label: 'opus' },
    { value: 'sonnet', label: 'sonnet' },
    { value: 'haiku', label: 'haiku' },
  ];
}
