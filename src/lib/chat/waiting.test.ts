import { describe, expect, it } from 'vitest';
import type { Item } from '$ai-chat/types.ts';
import { agentState, isWaitingForInput } from './waiting';

const permission = (decision: 'allow' | 'deny' | null): Item => ({
  kind: 'permission',
  requestId: 1,
  toolName: 'Bash',
  description: 'ls',
  input: {},
  decision,
});
const question = (decision: 'answered' | 'declined' | null): Item => ({
  kind: 'question',
  requestId: 2,
  input: {},
  title: 'Which?',
  questions: [],
  decision,
  answers: {},
});

describe('isWaitingForInput', () => {
  it('is false with no items, and with only text', () => {
    expect(isWaitingForInput([])).toBe(false);
    expect(isWaitingForInput([{ kind: 'note', text: 'hi' } as Item])).toBe(false);
  });

  it('is true while a permission or a question has no decision', () => {
    expect(isWaitingForInput([permission(null)])).toBe(true);
    expect(isWaitingForInput([question(null)])).toBe(true);
  });

  it('is false once every one has been answered', () => {
    expect(isWaitingForInput([permission('allow'), question('declined')])).toBe(false);
    expect(isWaitingForInput([permission('deny'), question('answered')])).toBe(false);
  });
});

describe('agentState', () => {
  const idle = { alive: true, canReconnect: false, ready: true, responded: true, busy: false, waitingForInput: false };

  it('asks for the next prompt once the agent is ready and has nothing to do', () => {
    expect(agentState(idle)).toBe('needs-prompt');
  });

  it('is working while starting up and while responding', () => {
    expect(agentState({ ...idle, ready: false })).toBe('working');
    expect(agentState({ ...idle, responded: false })).toBe('working');
    expect(agentState({ ...idle, busy: true })).toBe('working');
  });

  it('asks for an answer whatever else the living agent is doing', () => {
    for (const busy of [true, false]) {
      for (const ready of [true, false]) {
        expect(agentState({ ...idle, busy, ready, waitingForInput: true })).toBe('needs-answer');
      }
    }
  });

  it('keeps asking after a disconnect only while the agent can still be reached', () => {
    const gone = { alive: false, ready: false, responded: true, busy: false, waitingForInput: true };
    expect(agentState({ ...gone, canReconnect: true })).toBe('needs-answer');
    expect(agentState({ ...gone, canReconnect: false })).toBe('stopped');
    expect(agentState({ ...gone, canReconnect: true, waitingForInput: false })).toBe('stopped');
  });
});
