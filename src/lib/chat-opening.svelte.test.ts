// @vitest-environment jsdom
import { flushSync, mount, unmount } from 'svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import ChatTab from './ChatTab.svelte';

// Where the conversation is scrolled to when a past session is opened. jsdom has no layout, so the sizes of the log are made up here:
// the screen is 600px, and a conversation containing LONG is 1900px with its last message at 300px

const ipc = vi.hoisted(() => ({
  listeners: new Map<string, Set<(event: { payload: unknown }) => void>>(),
  reads: [] as { full: boolean; deliver: (record: string) => void }[],
}));

vi.mock('@tauri-apps/api/core', () => ({
  async invoke(cmd: string, args?: { sessionId?: string | null; full?: boolean }) {
    if (cmd === 'agent_start') return { cwd: null };
    if (cmd === 'persistent_sessions') return '';
    if (cmd !== 'claude_sessions') return null;
    if (!args?.sessionId) return '@@session other 1\n{"type":"last-prompt","lastPrompt":"Other session"}\n';
    return new Promise<string>((deliver) => ipc.reads.push({ full: args.full === true, deliver }));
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
  const session = { setMode: noop, setUseWrapMode: noop, on: noop, destroy: noop, getValue: () => '' };
  return {
    createEditSession: () => session,
    edit: () => ({
      session, getSession: () => session, getValue: () => '', setReadOnly: noop, setTheme: noop, setKeyboardHandler: noop,
      setOptions: noop, setSession: noop, setValue: noop, focus: noop, destroy: noop,
      renderer: { setScrollMargin: noop }, commands: { addCommand: noop },
    }),
  };
});
vi.mock('ace-builds/src-noconflict/mode-markdown', () => ({}));
vi.mock('ace-builds/src-noconflict/theme-monokai', () => ({}));
vi.mock('ace-builds/src-noconflict/keybinding-vscode', () => ({}));
vi.mock('ace-builds/src-noconflict/ext-language_tools', () => ({}));

const END = 1300;
const LAST_MESSAGE = 300 - 14;

let target: HTMLDivElement;
let component: Record<string, unknown> | undefined;
let processId = 0;

beforeEach(() => {
  target = document.createElement('div');
  document.body.append(target);
  processId = 0;
  ipc.reads = [];
});

afterEach(async () => {
  if (component) await unmount(component);
  component = undefined;
  target.remove();
  ipc.listeners.clear();
  vi.restoreAllMocks();
});

const reply = (text: string) => ({ type: 'assistant', message: { content: [{ type: 'text', text }] } });
const record = (text: string) => JSON.stringify(reply(text)) + '\n';
const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

function output(message: unknown) {
  for (const listener of ipc.listeners.get('agent_event') ?? []) listener({ payload: { id: processId, line: JSON.stringify(message) } });
  flushSync();
}

/** Opens the tab, and returns the log with made-up sizes once the tab waits for the record of the session */
async function open(props: Record<string, unknown>) {
  component = mount(ChatTab, {
    target,
    props: {
      target: 'local', active: true, agent: 'claude', generation: 1, allocateProcessId: () => ++processId, onTitleChange: () => {}, ...props,
    } as never,
  });
  const log = target.querySelector<HTMLDivElement>('.overflow-y-auto.space-y-3')!;
  let top = 0;
  const height = () => (log.textContent!.includes('LONG') ? 1900 : 600);
  log.style.fontSize = '14px';
  Object.defineProperties(log, {
    scrollTop: { get: () => top, set: (value: number) => (top = Math.max(0, Math.min(value, height() - 600))) },
    clientHeight: { get: () => 600 },
    scrollHeight: { get: height },
  });
  log.scrollTo = ((options: ScrollToOptions) => (log.scrollTop = options.top!)) as typeof log.scrollTo;
  vi.spyOn(Element.prototype, 'getBoundingClientRect').mockImplementation(function (this: Element) {
    return { top: this.hasAttribute('data-message') ? 300 - top : 0 } as DOMRect;
  });
  await vi.waitFor(() => expect(ipc.reads).toHaveLength(1));
  return log;
}

async function deliver(text: string) {
  ipc.reads.at(-1)!.deliver(record(text));
  await vi.waitFor(() => expect(target.textContent).toContain('resumed session'));
  await settle();
}

describe('opening a past session', () => {
  it('shows the last message from its first line, and stays there when output arrives', async () => {
    const log = await open({ initialResume: 'first' });
    await deliver('LONG reply');
    expect(log.scrollTop).toBe(LAST_MESSAGE);

    output(reply('more'));
    await settle();

    expect(log.scrollTop).toBe(LAST_MESSAGE);
    expect(ipc.reads[0].full).toBe(false);
  });

  it('does the same for a session chosen at the end of a long conversation', async () => {
    // Arrange: /resume goes to the end and shows the list
    const log = await open({ initialResume: 'first', initialSubmit: '/resume' });
    await deliver('LONG reply');
    // Queued messages wait for the agent's first output
    output({ type: 'control_response', response: { subtype: 'success', request_id: 'initialize', response: {} } });
    await vi.waitFor(() => expect(target.textContent).toContain('Other session'));
    await vi.waitFor(() => expect(log.scrollTop).toBe(END));
    log.dispatchEvent(new Event('scroll'));

    // Act: emptying the log makes the browser clip the position and send a scroll event
    [...target.querySelectorAll('button')].find((button) => button.textContent!.includes('Other session'))!.click();
    await vi.waitFor(() => expect(ipc.reads).toHaveLength(2));
    log.scrollTop = 0;
    log.dispatchEvent(new Event('scroll'));
    await deliver('LONG other reply');

    // Assert
    expect(log.scrollTop).toBe(LAST_MESSAGE);
  });

  it('shows the whole conversation from the beginning with initialFromTop', async () => {
    const log = await open({ initialResume: 'first', initialFromTop: true });
    log.dispatchEvent(new Event('scroll'));
    await deliver('LONG reply');

    expect(log.scrollTop).toBe(0);
    expect(ipc.reads[0].full).toBe(true);
  });

  it('follows the output after a conversation that fits on the screen', async () => {
    const log = await open({ initialResume: 'first', initialFromTop: true });
    await deliver('short reply');

    output(reply('LONG output'));
    await settle();

    // Up to the first line of the reply, not to the end
    expect(log.scrollTop).toBe(LAST_MESSAGE);
  });

  it('does not pull the user away from a long reply they are reading, until they are back at the end', async () => {
    // Arrange: held at the first line of the reply
    const log = await open({ initialResume: 'first', initialFromTop: true });
    await deliver('short reply');
    output(reply('LONG output'));
    await settle();
    log.dispatchEvent(new Event('scroll'));
    const scrollTo = vi.spyOn(log, 'scrollTo');

    // Act: read on, but not to the end
    log.scrollTop = 700;
    log.dispatchEvent(new Event('scroll'));
    output(reply('next reply'));
    await settle();

    // Assert
    expect(scrollTo).not.toHaveBeenCalled();

    log.scrollTop = END;
    log.dispatchEvent(new Event('scroll'));
    output(reply('another reply'));
    await settle();
    expect(scrollTo).toHaveBeenCalled();
  });
});
