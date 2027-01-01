// @vitest-environment jsdom
import { flushSync, mount, unmount } from 'svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import ChatTab from './ChatTab.svelte';

// When queued messages are sent and when they are kept, through a real ChatTab with Tauri's IPC and ACE mocked

const ipc = vi.hoisted(() => ({
  listeners: new Map<string, Set<(event: { payload: unknown }) => void>>(),
  calls: [] as { cmd: string; args: any }[],
  sessions: '',
  sandbox: true,
  failSandbox: false,
  failStart: false,
  failMessages: false,
  attachment: Promise.resolve(''),
}));
const ace = vi.hoisted(() => ({ value: '', change: () => {}, send: () => {} }));

vi.mock('@tauri-apps/api/core', () => ({
  async invoke(cmd: string, args?: any) {
    ipc.calls.push({ cmd, args });
    if (cmd === 'agent_write' && ipc.failMessages && JSON.parse(args.line).type === 'user') throw new Error('broken pipe');
    if (cmd === 'agent_start' && ipc.failStart) throw new Error('not found');
    if (cmd === 'agent_start') return { cwd: '/repo' };
    if (cmd === 'import_attachment') return ipc.attachment;
    if (cmd === 'claude_sessions') return ipc.sessions;
    if (cmd === 'persistent_sessions') return '';
    if (cmd === 'claude_sandbox_status') return ipc.sandbox;
    if (cmd === 'claude_sandbox_set') {
      if (ipc.failSandbox) throw new Error('read-only file');
      ipc.sandbox = args.enabled;
    }
    return null;
  },
}));
vi.mock('@tauri-apps/api/event', () => ({
  async listen(name: string, fn: (event: { payload: unknown }) => void) {
    ipc.listeners.set(name, (ipc.listeners.get(name) ?? new Set()).add(fn));
    return () => ipc.listeners.get(name)?.delete(fn);
  },
}));
vi.mock('ace-builds', () => {
  const noop = () => {};
  const position = { row: 0, column: 0 };
  const session = {
    doc: { createAnchor: () => ({ getPosition: () => position, setPosition: noop, detach: noop }) },
    insert: (_: unknown, text: string) => ((ace.value += text), ace.change(), position),
    setMode: noop, setUseWrapMode: noop, on: (_: string, fn: () => void) => (ace.change = fn), destroy: noop,
  };
  return {
    createEditSession: () => session,
    edit: () => ({
      session, getCursorPosition: () => position, moveCursorToPosition: noop, getSession: () => session, getValue: () => ace.value, setReadOnly: noop, setTheme: noop, setKeyboardHandler: noop,
      setOptions: noop, setSession: noop, focus: noop, destroy: noop, renderer: { setScrollMargin: noop },
      setValue: (text: string) => ((ace.value = text), ace.change()),
      commands: { addCommand: (command: { exec: () => void }) => (ace.send = command.exec) },
    }),
  };
});
vi.mock('ace-builds/src-noconflict/mode-markdown', () => ({}));
vi.mock('ace-builds/src-noconflict/theme-monokai', () => ({}));
vi.mock('ace-builds/src-noconflict/keybinding-vscode', () => ({}));
vi.mock('ace-builds/src-noconflict/ext-language_tools', () => ({}));

type Tab = { enqueue(text: string, options?: { hold?: boolean }): void; stopTurn(): Promise<boolean>; insertPaths(paths: string[]): void };
let target: HTMLDivElement;
let tab: (Tab & Record<string, unknown>) | undefined;
let processId = 0;

beforeEach(() => {
  target = document.createElement('div');
  document.body.append(target);
  HTMLElement.prototype.scrollTo = () => {};
  processId = 0;
  ace.value = '';
  Object.assign(ipc, { calls: [], sessions: '', sandbox: true, failSandbox: false, failStart: false, failMessages: false });
});
afterEach(async () => {
  if (tab) await unmount(tab);
  tab = undefined;
  target.remove();
  ipc.listeners.clear();
});

const settle = async () => {
  for (let i = 0; i < 3; i++) {
    await new Promise((resolve) => setTimeout(resolve, 0));
    flushSync();
  }
};
const writes = () => ipc.calls.filter((c) => c.cmd === 'agent_write').map((c) => JSON.parse(c.args.line));
const sent = () => writes().flatMap((m) => (m.type === 'user' ? [m.message.content] : m.method === 'turn/start' ? [m.params.input[0].text] : []));
const queueElement = () => target.querySelector('[data-annotate="message-queue"]');
const queued = () => [...(queueElement()?.querySelectorAll('textarea') ?? [])].map((t) => t.value);
const press = async (label: string) => {
  target.querySelector<HTMLButtonElement>(`button[aria-label="${label}"]`)!.click();
  await settle();
};
async function output(message: unknown) {
  for (const listener of ipc.listeners.get('agent_event') ?? []) listener({ payload: { id: processId, line: JSON.stringify(message) } });
  await settle();
}
async function type(text: string) {
  ace.value = text;
  ace.change();
  ace.send();
  await settle();
}
const endTurn = () => output({ type: 'result', subtype: 'success', num_turns: 1, result: 'ok' });
const interrupted = () => output({ type: 'result', subtype: 'error_during_execution', is_error: true });
const initialized = () => output({ type: 'control_response', response: { subtype: 'success', request_id: 'initialize', response: {} } });
const permission = { type: 'control_request', request_id: 'p1', request: { subtype: 'can_use_tool', tool_name: 'Bash', input: { command: 'ls' } } };

async function open(props: Record<string, unknown> = {}, answered = true) {
  tab = mount(ChatTab, {
    target,
    props: { target: 'local', active: true, agent: 'claude', generation: 1, allocateProcessId: () => ++processId, onTitleChange: () => {}, ...props } as never,
  }) as never;
  await vi.waitFor(() => expect(writes().length).toBeGreaterThan(0));
  await settle();
  if (answered && (props.agent ?? 'claude') === 'claude') await initialized();
}

describe('messages after Stop', () => {
  it('sends a message of the app that arrives after Stop', async () => {
    await open();
    await type('work');
    await press('Stop');
    await interrupted();

    tab!.enqueue('report');
    await settle();

    expect(sent()).toEqual(['work', 'report']);
  });

  it('sends both a report that arrived while stopping and what the user typed after it', async () => {
    await open();
    await type('work');
    await press('Stop');
    tab!.enqueue('report');
    await type('do this instead');
    await interrupted();
    await endTurn();

    expect(sent()).toEqual(['work', 'report', 'do this instead']);
  });

  it('keeps what was queued before Stop, also when a report goes past it', async () => {
    await open();
    await type('work');
    await type('old');
    await press('Stop');
    tab!.enqueue('report');
    await interrupted();
    await endTurn();

    expect(sent()).toEqual(['work', 'report']);
    expect(queued()).toEqual(['old']);
    expect(queueElement()!.textContent).toContain('held');
    await press('Resume');
    expect(sent()).toEqual(['work', 'report', 'old']);
  });

  it('sends the next message of the user first, and then what was held, in order', async () => {
    await open();
    await type('work');
    await type('old 1');
    await type('old 2');
    await press('Stop');
    await interrupted();
    await type('correction');
    expect(sent()).toEqual(['work', 'correction']);
    expect(queued()).toEqual(['old 1', 'old 2']);

    // The mark of what was held is gone by now, but it still comes after
    await type('correction 2');
    expect(queued()).toEqual(['correction 2', 'old 1', 'old 2']);
    for (let i = 0; i < 4; i++) await endTurn();
    expect(sent()).toEqual(['work', 'correction', 'correction 2', 'old 1', 'old 2']);
  });

  it('does the same while the agent is still stopping, without overtaking a report that waits', async () => {
    await open();
    await type('work');
    await type('old');
    await press('Stop');
    tab!.enqueue('report');
    await type('correction');
    await type('correction 2');
    expect(queued()).toEqual(['report', 'correction', 'correction 2', 'old']);
    await interrupted();
    for (let i = 0; i < 4; i++) await endTurn();
    expect(sent()).toEqual(['work', 'report', 'correction', 'correction 2', 'old']);
  });

  it('sends in the order of the queue after Resume, also what the user types then', async () => {
    await open();
    await type('work');
    await type('old 1');
    await type('old 2');
    await press('Stop');
    await interrupted();
    await press('Resume');
    await type('later');
    expect(queued()).toEqual(['old 2', 'later']);
    for (let i = 0; i < 3; i++) await endTurn();
    expect(sent()).toEqual(['work', 'old 1', 'old 2', 'later']);
  });
});

// The image is still being imported when the user presses Send on an idle agent
async function sendWithSlowImage(text: string) {
  let imported!: (path: string) => void;
  ipc.attachment = new Promise((resolve) => (imported = resolve));
  tab!.insertPaths(['/a.png']);
  await type(text);
  return async () => {
    imported('/tmp/a.png');
    await settle();
  };
}

describe('Stop while a message waits for its image', () => {
  it('holds the message, and does not release what the Stop held', async () => {
    await open();
    await type('work');
    await type('old');
    await press('Stop');
    await interrupted();
    const finishImage = await sendWithSlowImage('written before the second Stop ');
    tab!.enqueue('report');
    await settle();
    await press('Stop');
    await interrupted();
    await finishImage();

    expect(sent()).toEqual(['work', 'report']);
    expect(queued()).toEqual(['old', expect.stringContaining('written before the second Stop')]);
    expect(queueElement()!.textContent).toContain('2 held');
  });

  it('does not send what was held before a new message that still waits for its image', async () => {
    await open();
    await type('work');
    await type('old');
    await press('Stop');
    await interrupted();
    await type('correction');
    const finishImage = await sendWithSlowImage('look ');
    await endTurn();
    expect(sent()).toEqual(['work', 'correction']);
    await finishImage();
    expect(sent()).toEqual(['work', 'correction', expect.stringContaining('look')]);
    await endTurn();
    expect(sent().at(-1)).toBe('old');
  });

  it('sends the message when nothing was stopped meanwhile', async () => {
    await open();
    const finishImage = await sendWithSlowImage('look ');
    expect(sent()).toEqual([]);
    await finishImage();
    expect(sent()).toEqual([expect.stringContaining('/tmp/a.png')]);
  });
});

describe('holds that are not a Stop', () => {
  it('keeps what the user typed after a command that then failed, and sends a report past it', async () => {
    await open();
    await type('/plan');
    await type('plan this');
    tab!.enqueue('report');
    const request = writes().find((m) => m.request?.subtype === 'set_permission_mode');
    await output({ type: 'control_response', response: { request_id: request.request_id, subtype: 'error', error: 'refused' } });
    expect(sent()).toEqual(['report']);
    expect(queued()).toEqual(['plan this']);
  });

  it('keeps the rest when a message could not be written to the agent', async () => {
    await open();
    await type('work');
    await type('one');
    await type('two');
    ipc.failMessages = true;
    await endTurn();
    expect(sent()).toEqual(['work', 'one']);
    expect(queued()).toEqual(['two']);
    expect(queueElement()!.textContent).toContain('could not be reached');
  });

  it('sends a report after a command of the app failed', async () => {
    await open();
    await type('/plan nonsense');
    tab!.enqueue('report');
    await settle();
    expect(sent()).toEqual(['report']);
  });

  it('goes on after /resume when there is no session to list', async () => {
    await open();
    await type('work');
    await type('/resume');
    await type('next');
    await endTurn();
    expect(sent()).toEqual(['work', 'next']);
  });

  it('waits while the list of sessions is open, and goes on when the user sends something', async () => {
    ipc.sessions = '@@session other 1\n{"type":"last-prompt","lastPrompt":"Other session"}\n';
    await open();
    await type('work');
    await endTurn();
    await type('/resume');
    tab!.enqueue('report');
    await settle();
    expect(sent()).toEqual(['work']);
    expect(queueElement()!.textContent).toContain('session list');

    await type('next');
    await endTurn();
    expect(sent()).toEqual(['work', 'report', 'next']);
  });

  it('keeps the notice that is held on purpose, and sends a report past it', async () => {
    await open();
    tab!.enqueue('cut off', { hold: true });
    await settle();
    expect(sent()).toEqual([]);
    tab!.enqueue('report');
    await settle();
    expect(sent()).toEqual(['report']);
    expect(queued()).toEqual(['cut off']);
  });

  it('sends what was typed while the sandbox was switched', async () => {
    await open();
    void type('/sandbox off');
    ace.value = 'next';
    ace.send();
    await vi.waitFor(() => expect(processId).toBe(2));
    await settle();
    await initialized();
    expect(sent()).toEqual(['next']);
  });

  it('keeps what was typed while the sandbox was switched when that fails', async () => {
    ipc.failSandbox = true;
    await open();
    void type('/sandbox off');
    ace.value = 'next';
    ace.send();
    await settle();
    expect(sent()).toEqual([]);
    expect(queued()).toEqual(['next']);
  });
});

describe('restarts', () => {
  it('goes on after Reconnect, without what was held', async () => {
    await open({ persistent: true, initialAttach: 'p' });
    await output({ type: 'beckwell_live' });
    await type('work');
    await output({ type: 'user', message: { role: 'user', content: 'work' } });
    await type('old');
    await press('Stop');
    await interrupted();
    for (const listener of ipc.listeners.get('agent_exit') ?? []) listener({ payload: { id: processId, code: 1 } });
    await settle();
    tab!.enqueue('report');
    await settle();
    expect(sent()).toEqual(['work']);

    await press('Reconnect');
    await initialized();
    await output({ type: 'beckwell_live' });
    expect(sent()).toEqual(['work', 'report']);
    expect(queued()).toEqual(['old']);
  });

  it('keeps what was typed while the sandbox was switched when the agent does not start again', async () => {
    await open();
    ipc.failStart = true;
    void type('/sandbox off');
    ace.value = 'next';
    ace.send();
    await vi.waitFor(() => expect(processId).toBe(2));
    await settle();
    expect(queued()).toEqual(['next']);
    expect(queueElement()!.textContent).toContain('the sandbox was not switched');
  });

  it('does not take a message off the queue before the agent has answered anything', async () => {
    await open({ initialSubmit: 'first' }, false);
    expect(sent()).toEqual([]);
    expect(queued()).toEqual(['first']);
    await initialized();
    expect(sent()).toEqual(['first']);
  });

  it('keeps what was queued at a Restart, and sends a later report', async () => {
    await open();
    await type('work');
    await type('old');
    await press('More actions');
    [...target.querySelectorAll('button')].find((b) => b.textContent?.trim() === 'Restart')!.click();
    await vi.waitFor(() => expect(processId).toBe(2));
    await settle();
    await initialized();
    expect(queued()).toEqual(['old']);
    tab!.enqueue('report');
    await settle();
    expect(sent()).toEqual(['work', 'report']);
  });

  it('sends what was typed after Stop when Codex is restarted to end a command', async () => {
    await open({ agent: 'codex' });
    const answer = async (method: string, result: unknown) => {
      await vi.waitFor(() => expect(writes().at(-1)?.method ?? '').toBe(method));
      await output({ id: writes().at(-1).id, result });
    };
    const thread = { thread: { id: 't', turns: [] }, cwd: '/repo' };
    await output({ id: writes()[0].id, result: {} });
    await output({ id: writes().find((m) => m.method === 'thread/start').id, result: thread });
    await type('work');
    await answer('turn/start', { turn: { id: 'u1' } });
    await output({ method: 'item/started', params: { threadId: 't', item: { type: 'commandExecution', id: 'c', command: 'sleep 99' } } });
    await press('Stop');
    await type('do this instead');
    await output({ method: 'turn/completed', params: { threadId: 't', turn: { id: 'u1', status: 'interrupted' } } });
    await vi.waitFor(() => expect(processId).toBe(2));
    await settle();
    await output({ id: writes().findLast((m) => m.method === 'initialize').id, result: {} });
    await output({ id: writes().findLast((m) => m.method === 'thread/resume').id, result: thread });

    expect(sent()).toEqual(['work', 'do this instead']);
  });
});

it('does not send while a permission request of a turn the agent began by itself is open', async () => {
  await open();
  await output(permission);
  tab!.enqueue('report');
  await settle();
  expect(sent()).toEqual([]);
  expect(queueElement()!.textContent).toContain('your answer');
  await press('Deny');
  expect(sent()).toEqual(['report']);
});

it('queues what the user types while such a request is open', async () => {
  await open();
  await output(permission);
  await type('next');
  expect(sent()).toEqual([]);
  expect(queued()).toEqual(['next']);
  await press('Deny');
  expect(sent()).toEqual(['next']);
});
