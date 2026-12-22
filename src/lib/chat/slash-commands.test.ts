import { describe, expect, it } from 'vitest';
import { createClaudeProtocol } from '$ai-chat/claude.ts';
import { commandCompletions, isCommandPrefix, isResumeCommand, matchesCommand, withAppCommands } from './slash-commands';
import { CLAUDE_HOST_COMMANDS } from '$ai-chat/claude-commands.ts';
import type { ChatHost, Item, ModelChoice, SlashCommand } from '$ai-chat/types.ts';

function createHost() {
  const items: Item[] = [];
  const written: any[] = [];
  const state = { commands: null as SlashCommand[] | null, models: null as ModelChoice[] | null, ready: false };
  const host: ChatHost = {
    items,
    push: (item) => void items.push(item),
    note: (text, level = 'info') => void items.push({ kind: 'note', text, level }),
    scrollToBottom: () => {},
    write: async (payload) => {
      written.push(payload);
      return true;
    },
    setBusy: () => {},
    setReady: (value) => void (state.ready = value),
    setSession: () => {},
    setUsage: () => {},
    setWorkingDirectory: () => {},
    setCommands: (commands) => void (state.commands = commands),
    setModels: (models) => void (state.models = models),
    clear: () => void items.splice(0),
    restart: () => {},
    interruptFailed: () => {},
  };
  const protocol = createClaudeProtocol(host, { resume: null, readClaudeSessions: async () => '' });
  return { protocol, items, written, state };
}

describe('withAppCommands', () => {
  it('adds the chat tab\'s /resume first and drops the agent\'s command with the same name', () => {
    // Arrange
    const reported = [
      { name: 'model', description: 'Set the model', argumentHint: '<model>' },
      { name: 'resume', description: 'from the agent', argumentHint: '' },
    ];

    // Act
    const commands = withAppCommands(reported);

    // Assert
    expect(commands.map((command) => command.name)).toEqual(['resume', 'model']);
    expect(commands[0].description).not.toBe('from the agent');
  });
});

describe('isResumeCommand', () => {
  it.each([
    ['/resume', true],
    ['/resume  ', true],
    ['/resume abc', false],
    ['/resumed', false],
    ['please /resume', false],
  ])('%j → %s', (text, expected) => {
    expect(isResumeCommand(text)).toBe(expected);
  });
});

describe('matchesCommand', () => {
  it('matches the host commands with a one-line argument, and nothing else', () => {
    // Arrange
    const inputs = ['/rc', '/rc off', ' /status ', '/sandbox on', '/model sonnet', '/rcx', '/status\nplease', 'rc'];

    // Act
    const matched = inputs.map((text) => matchesCommand(text, CLAUDE_HOST_COMMANDS));

    // Assert
    expect(matched).toEqual([true, true, true, true, false, false, false, false]);
  });

  it('matches nothing when the agent has no host commands (Codex)', () => {
    expect(matchesCommand('/rc', [])).toBe(false);
  });
});

describe('isCommandPrefix', () => {
  it.each([
    [0, '/', true],
    [0, '/mod', true],
    [0, '/plugin-dev:create-plugin', true],
    [0, '/model son', false],
    [0, 'see /mod', false],
    [0, '', false],
    [1, '/mod', false],
  ])('line %i, %j → %s', (row, before, expected) => {
    expect(isCommandPrefix(row, before)).toBe(expected);
  });
});

describe('commandCompletions', () => {
  it('truncates long argument descriptions', () => {
    // Arrange
    const commands = [{ name: 'compact', description: '', argumentHint: '<optional custom summarization instructions>' }];

    // Act
    const [completion] = commandCompletions(commands);

    // Assert
    expect(completion.meta).toBe('<optional custom su…');
    expect(completion.meta.length).toBe(20);
  });

  it('adds a leading / and scores that keep the order passed in', () => {
    // Arrange
    const commands = [
      { name: 'resume', description: 'Resume', argumentHint: '' },
      { name: 'model', description: 'Set the model', argumentHint: '<model>' },
    ];

    // Act
    const completions = commandCompletions(commands);

    // Assert
    expect(completions).toEqual([
      { caption: '/resume', value: '/resume ', meta: '', docText: 'Resume', score: 2 },
      { caption: '/model', value: '/model ', meta: '<model>', docText: 'Set the model', score: 1 },
    ]);
  });
});

describe('slash commands and models in createClaudeProtocol', () => {
  it('sends initialize at startup before becoming ready, and passes on the commands and models in the reply', async () => {
    // Arrange
    const { protocol, written, state } = createHost();

    // Act
    await protocol.start();
    protocol.handleMessage({
      type: 'control_response',
      response: {
        subtype: 'success',
        request_id: 'initialize',
        response: {
          commands: [{ name: 'model', description: 'Set the model', argumentHint: '<model>', builtin: true }, { name: 'coding' }, { description: 'no name' }],
          models: [
            { value: 'default', displayName: 'Default (recommended)' },
            { value: 'sonnet', displayName: 'Sonnet 5.5' },
            { value: 'claude-opus-5' },
          ],
        },
      },
    });

    // Assert
    expect(written).toEqual([{ type: 'control_request', request_id: 'initialize', request: { subtype: 'initialize' } }]);
    expect(state.ready).toBe(true);
    expect(state.commands).toEqual([
      { name: 'model', description: 'Set the model', argumentHint: '<model>' },
      { name: 'coding', description: '', argumentHint: '' },
    ]);
    expect(state.models).toEqual([
      { value: 'sonnet', label: 'Sonnet 5.5' },
      { value: 'claude-opus-5', label: 'claude-opus-5' },
    ]);
  });

  it('shows nothing even if initialize returns an error', async () => {
    // Arrange
    const { protocol, items, state } = createHost();
    await protocol.start();

    // Act
    protocol.handleMessage({ type: 'control_response', response: { subtype: 'error', request_id: 'initialize', error: 'unsupported' } });

    // Assert
    expect(items).toEqual([]);
    expect(state.commands).toBeNull();
  });

  it('setModel sends set_model, turns an empty string into default, and shows the reason on failure', async () => {
    // Arrange
    const { protocol, items, written } = createHost();

    // Act
    await protocol.setModel?.('sonnet');
    await protocol.setModel?.('');
    protocol.handleMessage({ type: 'control_response', response: { subtype: 'success', request_id: 'set-model-1' } });
    protocol.handleMessage({ type: 'control_response', response: { subtype: 'error', request_id: 'set-model-2', error: 'Unknown model' } });

    // Assert
    expect(written).toEqual([
      { type: 'control_request', request_id: 'set-model-1', request: { subtype: 'set_model', model: 'sonnet' } },
      { type: 'control_request', request_id: 'set-model-2', request: { subtype: 'set_model', model: 'default' } },
    ]);
    expect(items).toEqual([{ kind: 'note', text: 'Could not change the model: Unknown model', level: 'error' }]);
  });

  it('turns command output into a note and still matches tool results as before', () => {
    // Arrange
    const { protocol, items } = createHost();
    protocol.handleMessage({ type: 'assistant', message: { content: [{ type: 'tool_use', id: 't1', name: 'Read', input: {} }] } });

    // Act
    protocol.handleMessage({ type: 'user', message: { content: '<local-command-stdout>Set model to `sonnet`</local-command-stdout>' } });
    protocol.handleMessage({ type: 'user', message: { content: '<local-command-stdout></local-command-stdout>' } });
    protocol.handleMessage({ type: 'user', message: { content: [{ type: 'tool_result', tool_use_id: 't1', content: '中身' }] } });

    // Assert
    expect(items).toEqual([
      { kind: 'tool_use', toolUseId: 't1', name: 'Read', input: {}, result: '中身', isError: false },
      { kind: 'note', text: 'Set model to `sonnet`', level: 'info' },
    ]);
  });

  it('clears the items on screen when /clear restarts the conversation', () => {
    // Arrange
    const { protocol, items } = createHost();
    protocol.handleMessage({ type: 'assistant', message: { content: [{ type: 'text', text: '前の会話' }] } });

    // Act
    protocol.handleMessage({ type: 'conversation_reset', new_conversation_id: 'x', trigger: 'clear' });

    // Assert
    expect(items).toEqual([{ kind: 'note', text: '(conversation cleared)', level: 'info' }]);
  });
});
