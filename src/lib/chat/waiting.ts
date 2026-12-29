import type { Item } from '$ai-chat/types.ts';

// Whether it is the user's turn (CYBERNEURA-DEV-1105).
//
// While a permission request or question item is waiting for a reply, it is the user, not the agent, who is
// holding things up. ChatTab uses this to hide the "working…" indicator, and the page marks the tab and changes its color
// (so you notice a background tab waiting for Allow / Deny).
export function isWaitingForInput(items: readonly Item[]): boolean {
  return items.some(isUnanswered);
}

/** A permission request or question item without an answer */
export function isUnanswered(item: Item): boolean {
  return (item.kind === 'permission' || item.kind === 'question') && !item.decision;
}

/**
 * The agent's state shown in the tab bar indicator.
 * needs-answer means waiting for a reply to a permission request or question; needs-prompt means waiting for the next instruction (both are the user's turn)
 */
export type AgentState = 'stopped' | 'needs-answer' | 'working' | 'needs-prompt';

export type AgentSituation = {
  /** Whether the process is starting or running */
  alive: boolean;
  /** The local relay has dropped, but the agent is still running on the connection target and can be reconnected (persistent session) */
  canReconnect: boolean;
  ready: boolean;
  /** Output has arrived from the current process. Claude becomes ready as soon as the app has written its first request to it, so ready is set even for a target that cannot connect */
  responded: boolean;
  busy: boolean;
  waitingForInput: boolean;
};

export function agentState(now: AgentSituation): AgentState {
  // Items waiting for a reply stay unanswered even after the process ends. Once there is nowhere to deliver the reply, do not prompt
  if (now.waitingForInput && (now.alive || now.canReconnect)) return 'needs-answer';
  if (!now.alive) return 'stopped';
  return now.busy || !now.ready || !now.responded ? 'working' : 'needs-prompt';
}
