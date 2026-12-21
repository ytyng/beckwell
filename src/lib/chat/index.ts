import { createClaudeProtocol } from '$ai-chat/claude.ts';
import { createCodexProtocol } from '$ai-chat/codex.ts';
import { createAcpProtocol } from '$ai-chat/acp.ts';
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
    default:
      return createClaudeProtocol(host, options);
  }
}

// Models selectable at startup. If empty, the model selector is not shown.
// For Claude, this is replaced after startup by the list the agent reports (ChatHost.setModels).
// Codex follows the default in the remote ~/.codex/config.toml. OpenCode shows only the list reported after startup
export function modelChoices(agent: ChatAgent): ModelChoice[] {
  if (agent !== 'claude') return [];
  return [
    { value: 'opus', label: 'opus' },
    { value: 'sonnet', label: 'sonnet' },
    { value: 'haiku', label: 'haiku' },
  ];
}
