import { describe, expect, it } from 'vitest';
import type { Item } from '$ai-chat/types.ts';
import { isWaitingForInput } from './waiting';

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
