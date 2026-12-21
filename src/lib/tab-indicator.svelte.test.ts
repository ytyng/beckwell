// @vitest-environment jsdom
import { flushSync, mount, unmount } from 'svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import Page from '../routes/+page.svelte';
import ChatTab from './ChatTab.svelte';

// Run from the agent's output through to the tab bar dot, mocking Tauri's IPC and ACE

const ipc = vi.hoisted(() => ({
  listeners: new Map<string, Set<(event: { payload: unknown }) => void>>(),
  start: null as Promise<{ cwd: null }> | null,
  started: 0,
  restoreTabs: false,
  saved: [] as string[],
  aceFocus: 0,
}));

vi.mock('@tauri-apps/api/core', () => ({
  async invoke(cmd: string, args?: { state?: string }) {
    switch (cmd) {
      case 'reset_shells':
        return { nextTabId: 1, generation: 1 };
      case 'agent_reset':
        return { highestId: 0, generation: 1 };
      case 'get_targets':
        return { targets: [], error: null };
      case 'get_startup_settings':
        return { tab: null, restoreTabs: ipc.restoreTabs };
      case 'tab_state_save':
        ipc.saved.push(args!.state!);
        return null;
      case 'take_cli_requests':
        return [];
      case 'session_summaries_load':
        return {};
      case 'agent_start':
        ipc.started++;
        return ipc.start ?? { cwd: null };
      case 'claude_sessions':
      case 'persistent_sessions':
        return '';
      default:
        return null;
    }
  },
}));
vi.mock('@tauri-apps/api/event', () => ({
  async listen(name: string, fn: (event: { payload: unknown }) => void) {
    const subscribers = ipc.listeners.get(name) ?? new Set();
    ipc.listeners.set(name, subscribers.add(fn));
    return () => subscribers.delete(fn);
  },
}));
vi.mock('@tauri-apps/api/window', () => ({ getCurrentWindow: () => ({ onDragDropEvent: async () => () => {} }) }));
vi.mock('$lib/show-window', () => ({ showWindowAfterFirstPaint: () => {} }));
vi.mock('$lib/terminal-session', () => ({ TERMINAL_BG_COLOR: '#141414', TerminalSession: class {} }));
vi.mock('ace-builds', () => {
  const noop = () => {};
  const session = { setMode: noop, setUseWrapMode: noop, on: noop, destroy: noop, getValue: () => '' };
  return {
    createEditSession: () => session,
    edit: () => ({
      session, getSession: () => session, getValue: () => '', setReadOnly: noop, setTheme: noop, setKeyboardHandler: noop,
      setOptions: noop, setSession: noop, setValue: noop, focus: () => void ipc.aceFocus++, destroy: noop,
      renderer: { setScrollMargin: noop }, commands: { addCommand: noop },
    }),
  };
});
vi.mock('ace-builds/src-noconflict/mode-markdown', () => ({}));
vi.mock('ace-builds/src-noconflict/theme-monokai', () => ({}));
vi.mock('ace-builds/src-noconflict/keybinding-vscode', () => ({}));
vi.mock('ace-builds/src-noconflict/ext-language_tools', () => ({}));

let target: HTMLDivElement;
let mounted: Record<string, unknown>[] = [];

beforeEach(() => {
  target = document.createElement('div');
  document.body.append(target);
  HTMLElement.prototype.scrollTo = () => {};
});

afterEach(async () => {
  for (const component of mounted) await unmount(component);
  mounted = [];
  target.remove();
  ipc.listeners.clear();
  ipc.start = null;
  ipc.started = 0;
  ipc.restoreTabs = false;
  ipc.saved = [];
  ipc.aceFocus = 0;
});

function emit(name: string, payload: unknown) {
  for (const listener of ipc.listeners.get(name) ?? []) listener({ payload });
  flushSync();
}
const line = (message: unknown) => emit('agent_event', { id: 1, line: JSON.stringify(message) });
const firstOutput = () => line({ type: 'control_response', response: { subtype: 'success', request_id: 'initialize', response: {} } });
const askPermission = () => line({ type: 'control_request', request_id: 'p', request: { subtype: 'can_use_tool', tool_name: 'Bash', input: {} } });
const exit = () => emit('agent_exit', { id: 1, code: 1 });
const find = (selector: string) => target.querySelector(selector);

/** Show only a chat tab, and return a function that returns the last reported state */
function mountChat(extra: Record<string, unknown> = {}) {
  let state: string | undefined;
  const props = {
    target: 'local', active: true, agent: 'claude', generation: 1, allocateProcessId: () => 1, onTitleChange: () => {},
    onAgentStateChange: (next: string) => (state = next), ...extra,
  };
  mounted.push(mount(ChatTab, { target, props: props as never }));
  return () => state;
}
const persistent = { persistent: true, target: 'server', initialAttach: 'existing' };

describe('tab bar', () => {
  it('follows the agent from startup to a permission request and back', async () => {
    mounted.push(mount(Page, { target }));
    await vi.waitFor(() => expect(find('[aria-label="Tab 1, working"]')).toBeTruthy());

    firstOutput();
    await vi.waitFor(() => expect(find('[aria-label="Tab 1, ready for your next prompt"]')).toBeTruthy());

    askPermission();
    expect(find('[aria-label="Tab 1, waiting for your answer"].tab-answer-indicator')).toBeTruthy();
    expect(find('[aria-label="Waiting for your input"]')).toBeTruthy();

    (find('[aria-label="Allow"]') as HTMLButtonElement).click();
    flushSync();
    expect(find('.tab-answer-indicator')).toBeNull();
    expect(find('[aria-label="Waiting for your input"]')).toBeNull();
  });

  it('shows the red circle while the tab is being renamed', async () => {
    mounted.push(mount(Page, { target }));
    await vi.waitFor(() => expect(find('[aria-label="Tab 1, working"]')).toBeTruthy());
    find('[aria-label="Tab 1, working"]')!.closest('button')!.dispatchEvent(new MouseEvent('dblclick', { bubbles: true }));
    flushSync();

    askPermission();

    expect(find('[aria-label="Tab name"]')).toBeTruthy();
    expect(find('.tab-answer-indicator')).toBeTruthy();
  });
});

describe('tab reorder', () => {
  it('reorders the tab bar when a tab is dragged before another', async () => {
    // Arrange
    mounted.push(mount(Page, { target }));
    await vi.waitFor(() => expect(find('[data-tab-id]')).toBeTruthy());
    emit('menu_action', 'new_tab');
    await vi.waitFor(() => expect(target.querySelectorAll('[data-tab-id]').length).toBe(2));
    const items = () => Array.from(target.querySelectorAll<HTMLElement>('[data-tab-id]'));
    const [first, second] = items();
    const bar = first.parentElement!;
    const box = (left: number, width: number) => ({ left, right: left + width, top: 0, bottom: 32, width, height: 32 }) as DOMRect;
    bar.getBoundingClientRect = () => box(0, 400);
    first.getBoundingClientRect = () => box(0, 100);
    second.getBoundingClientRect = () => box(100, 100);
    // The DOM of tab contents (chat tab and new tab screen) does not move when reordering (if it moves, WebKit drops the focus and scroll position)
    const contentOrder = () => Array.from(find('[data-annotate="tab-content"]')!.children);
    const contentBefore = contentOrder();
    bar.setPointerCapture = () => {};
    bar.hasPointerCapture = () => false;
    const pointer = (type: string, at: EventTarget, x: number, buttons = 1) =>
      at.dispatchEvent(new PointerEvent(type, { bubbles: true, button: 0, buttons, isPrimary: true, pointerId: 1, clientX: x, clientY: 10 }));

    // Act
    pointer('pointerdown', second.querySelector('button')!, 150);
    pointer('pointermove', window, 20);
    pointer('pointerup', window, 20, 0);
    flushSync();

    // Assert
    expect(items().map((item) => item.dataset.tabId)).toEqual([second.dataset.tabId, first.dataset.tabId]);
    expect(contentOrder()).toEqual(contentBefore);
  });
});

describe('tab bar focus', () => {
  async function twoTabs() {
    mounted.push(mount(Page, { target }));
    await vi.waitFor(() => expect(find('[data-tab-id]')).toBeTruthy());
    emit('menu_action', 'new_tab');
    await vi.waitFor(() => expect(target.querySelectorAll('[data-tab-id]').length).toBe(2));
    return Array.from(target.querySelectorAll<HTMLElement>('[data-tab-id]'));
  }

  it.each([
    ['the body (WebKit)', () => (document.activeElement as HTMLElement | null)?.blur()],
    ['the pressed tab button (Chromium)', (chat: HTMLElement) => chat.querySelector('button')!.focus()],
  ])('puts the focus back into the front tab after a drag when pressing the tab moved it to %s', async (_name, moveFocus) => {
    // Arrange
    const [chat] = await twoTabs();
    chat.querySelector('button')!.click();
    flushSync();
    const bar = chat.parentElement!;
    const box = (left: number, width: number) => ({ left, right: left + width, top: 0, bottom: 32, width, height: 32 }) as DOMRect;
    bar.getBoundingClientRect = () => box(0, 400);
    bar.setPointerCapture = () => {};
    bar.hasPointerCapture = () => false;
    const pointer = (type: string, at: EventTarget, x: number, buttons = 1) =>
      at.dispatchEvent(new PointerEvent(type, { bubbles: true, button: 0, buttons, isPrimary: true, pointerId: 1, clientX: x, clientY: 10 }));
    pointer('pointerdown', chat.querySelector('button')!, 20);
    moveFocus(chat);
    const focusesBefore = ipc.aceFocus;

    // Act
    pointer('pointermove', window, 300);
    pointer('pointerup', window, 450, 0);

    // Assert
    expect(ipc.aceFocus).toBe(focusesBefore + 1);
  });

  it('leaves the focus alone after a drag when it is somewhere other than the tab bar or the body', async () => {
    // Arrange
    const [chat] = await twoTabs();
    const elsewhere = document.createElement('textarea');
    document.body.append(elsewhere);
    const bar = chat.parentElement!;
    const box = (left: number, width: number) => ({ left, right: left + width, top: 0, bottom: 32, width, height: 32 }) as DOMRect;
    bar.getBoundingClientRect = () => box(0, 400);
    bar.setPointerCapture = () => {};
    bar.hasPointerCapture = () => false;
    const pointer = (type: string, at: EventTarget, x: number, buttons = 1) =>
      at.dispatchEvent(new PointerEvent(type, { bubbles: true, button: 0, buttons, isPrimary: true, pointerId: 1, clientX: x, clientY: 10 }));
    pointer('pointerdown', chat.querySelector('button')!, 20);
    elsewhere.focus();
    const focusesBefore = ipc.aceFocus;

    // Act
    pointer('pointermove', window, 300);
    pointer('pointerup', window, 450, 0);

    // Assert
    const focusedAfter = document.activeElement;
    elsewhere.remove();
    expect(focusedAfter).toBe(elsewhere);
    expect(ipc.aceFocus).toBe(focusesBefore);
  });

  it('puts the focus back into the front tab when the tab being renamed is itself dragged (its name input already lost focus)', async () => {
    // Arrange
    const [chat] = await twoTabs();
    chat.querySelector('button')!.click();
    flushSync();
    chat.querySelector('button')!.dispatchEvent(new MouseEvent('dblclick', { bubbles: true }));
    flushSync();
    const input = find('[aria-label="Tab name"]') as HTMLInputElement;
    input.blur();
    flushSync();
    const bar = chat.parentElement!;
    const box = (left: number, width: number) => ({ left, right: left + width, top: 0, bottom: 32, width, height: 32 }) as DOMRect;
    bar.getBoundingClientRect = () => box(0, 400);
    bar.setPointerCapture = () => {};
    bar.hasPointerCapture = () => false;
    const focusesBefore = ipc.aceFocus;
    const pointer = (type: string, at: EventTarget, x: number, buttons = 1) =>
      at.dispatchEvent(new PointerEvent(type, { bubbles: true, button: 0, buttons, isPrimary: true, pointerId: 1, clientX: x, clientY: 10 }));

    // Act
    pointer('pointerdown', chat, 20);
    pointer('pointermove', window, 300);
    pointer('pointerup', window, 450, 0);

    // Assert
    expect(ipc.aceFocus).toBe(focusesBefore + 1);
  });

  it('commits the tab name being edited when another tab starts to be dragged', async () => {
    // Arrange
    const [chat, launcher] = await twoTabs();
    chat.querySelector('button')!.dispatchEvent(new MouseEvent('dblclick', { bubbles: true }));
    flushSync();
    const input = find('[aria-label="Tab name"]') as HTMLInputElement;
    input.value = 'Renamed';
    input.dispatchEvent(new Event('input', { bubbles: true }));
    flushSync();
    const bar = chat.parentElement!;
    const box = (left: number, width: number) => ({ left, right: left + width, top: 0, bottom: 32, width, height: 32 }) as DOMRect;
    bar.getBoundingClientRect = () => box(0, 400);
    bar.setPointerCapture = () => {};
    bar.hasPointerCapture = () => false;
    const pointer = (type: string, at: EventTarget, x: number, buttons = 1) =>
      at.dispatchEvent(new PointerEvent(type, { bubbles: true, button: 0, buttons, isPrimary: true, pointerId: 1, clientX: x, clientY: 10 }));

    // Act
    pointer('pointerdown', launcher.querySelector('button')!, 150);
    pointer('pointermove', window, 300);
    flushSync();

    // Assert
    pointer('pointerup', window, 450, 0);
    expect(find('[aria-label="Tab name"]')).toBeNull();
    expect(chat.textContent).toContain('Renamed');
  });
});

describe('tab reorder saving', () => {
  it('writes the new order at once instead of waiting for the usual delay', async () => {
    // Arrange
    ipc.restoreTabs = true;
    mounted.push(mount(Page, { target }));
    await vi.waitFor(() => expect(find('[data-tab-id]')).toBeTruthy());
    emit('menu_action', 'new_tab');
    await vi.waitFor(() => expect(target.querySelectorAll('[data-tab-id]').length).toBe(2));
    // Let the save scheduled on open (1 second later) finish before reordering
    await new Promise((resolve) => setTimeout(resolve, 1_200));
    const savedBefore = ipc.saved.length;
    const [first, second] = Array.from(target.querySelectorAll<HTMLElement>('[data-tab-id]'));
    const bar = first.parentElement!;
    const box = (left: number, width: number) => ({ left, right: left + width, top: 0, bottom: 32, width, height: 32 }) as DOMRect;
    bar.getBoundingClientRect = () => box(0, 400);
    first.getBoundingClientRect = () => box(0, 100);
    second.getBoundingClientRect = () => box(100, 100);
    bar.setPointerCapture = () => {};
    bar.hasPointerCapture = () => false;
    const pointer = (type: string, at: EventTarget, x: number, buttons = 1) =>
      at.dispatchEvent(new PointerEvent(type, { bubbles: true, button: 0, buttons, isPrimary: true, pointerId: 1, clientX: x, clientY: 10 }));

    // Act
    pointer('pointerdown', second.querySelector('button')!, 150);
    pointer('pointermove', window, 20);
    pointer('pointerup', window, 20, 0);

    // Assert
    await vi.waitFor(() => expect(ipc.saved.length).toBe(savedBefore + 1), { timeout: 400 });
    expect(JSON.parse(ipc.saved.at(-1)!).tabs.map((tab: { kind: string }) => tab.kind)).toEqual(['launcher', 'chat']);
  });
});

describe('chat tab state', () => {
  it('is not ready for a prompt until the process says something', async () => {
    const state = mountChat();
    await vi.waitFor(() => expect(find('[aria-label="Send"]')).toBeTruthy());
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(state()).toBe('working');

    firstOutput();
    await vi.waitFor(() => expect(state()).toBe('needs-prompt'));
  });

  it('asks for an answer that arrives before agent_start returns', async () => {
    let resolveStart = (_value: { cwd: null }) => {};
    ipc.start = new Promise((resolve) => (resolveStart = resolve));
    const state = mountChat(persistent);
    await vi.waitFor(() => expect(ipc.started).toBe(1));
    flushSync();
    expect(state()).toBe('working');

    askPermission();
    expect(state()).toBe('needs-answer');

    resolveStart({ cwd: null });
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(state()).toBe('needs-answer');
  });

  it('stops asking when a normal agent exits unanswered', async () => {
    const state = mountChat();
    await vi.waitFor(() => expect(state()).toBe('working'));
    askPermission();
    expect(state()).toBe('needs-answer');
    exit();
    expect(state()).toBe('stopped');
  });

  it('stops asking when the agent exits before agent_start returns', async () => {
    ipc.start = new Promise(() => {});
    const state = mountChat();
    await vi.waitFor(() => expect(ipc.started).toBe(1));
    askPermission();
    expect(state()).toBe('needs-answer');
    exit();
    expect(state()).toBe('stopped');
  });

  it('keeps asking when only the connection to a persistent session is lost', async () => {
    const state = mountChat(persistent);
    await vi.waitFor(() => expect(state()).toBe('working'));
    askPermission();
    line({ type: 'beckwell_live' });
    exit();
    expect(state()).toBe('needs-answer');
  });

  it('stops asking as soon as a persistent session reports its end', async () => {
    const state = mountChat(persistent);
    await vi.waitFor(() => expect(state()).toBe('working'));
    askPermission();
    line({ type: 'beckwell_live' });
    line({ type: 'beckwell_session_ended' });
    expect(state()).toBe('stopped');
    exit();
    expect(state()).toBe('stopped');
  });

  it('shows nothing when the process cannot be started', async () => {
    ipc.start = Promise.reject(new Error('No such directory'));
    const state = mountChat();
    await vi.waitFor(() => expect(target.textContent).toContain('No such directory'));
    flushSync();
    expect(state()).toBe('stopped');
  });
});

describe('background tasks in the chat tab', () => {
  const tasks = (list: unknown[]) => line({ type: 'system', subtype: 'background_tasks_changed', tasks: list });
  const shell = { task_id: 'b1', task_type: 'local_bash', description: 'Sleep 8 seconds', start_time: 0 };

  it('shows the running background tasks under the input after the turn ends, and hides them when they finish', async () => {
    mountChat();
    await vi.waitFor(() => expect(ipc.started).toBe(1));
    firstOutput();

    tasks([shell]);
    line({ duration_api_ms: 1, type: 'result', subtype: 'success', result: 'OK', num_turns: 1 });
    expect(find('[data-annotate="background-tasks"]')?.textContent).toContain('1 background task');

    tasks([]);
    expect(find('[data-annotate="background-tasks"]')).toBeNull();
  });

  it('forgets the tasks of the previous process on Restart', async () => {
    let next = 0;
    mountChat({ allocateProcessId: () => ++next });
    await vi.waitFor(() => expect(ipc.started).toBe(1));
    firstOutput();
    tasks([shell]);
    expect(find('[data-annotate="background-tasks"]')).toBeTruthy();

    (find('[aria-label="More actions"]') as HTMLButtonElement).click();
    flushSync();
    (Array.from(target.querySelectorAll('[role="menuitem"]')).find((b) => b.textContent?.trim() === 'Restart') as HTMLButtonElement).click();
    await vi.waitFor(() => expect(ipc.started).toBe(2));

    expect(find('[data-annotate="background-tasks"]')).toBeNull();
  });

  it('keeps the tasks when only the connection to a persistent session is lost, and forgets them when it ends', async () => {
    mountChat(persistent);
    await vi.waitFor(() => expect(ipc.started).toBe(1));
    tasks([shell]);
    line({ type: 'beckwell_live' });

    exit();
    expect(find('[data-annotate="background-tasks"]')?.textContent).toContain('1 background task');

    unmount(mounted.pop()!);
    mountChat(persistent);
    await vi.waitFor(() => expect(ipc.started).toBe(2));
    tasks([shell]);
    line({ type: 'beckwell_live' });
    line({ type: 'beckwell_session_ended' });
    exit();
    expect(find('[data-annotate="background-tasks"]')).toBeNull();
  });

  it('keeps the tasks when reconnecting to the same persistent session fails before the replay', async () => {
    mountChat(persistent);
    await vi.waitFor(() => expect(ipc.started).toBe(1));
    tasks([shell]);
    line({ type: 'beckwell_live' });
    exit();

    (find('[aria-label="Reconnect"]') as HTMLButtonElement).click();
    await vi.waitFor(() => expect(ipc.started).toBe(2));
    expect(find('[data-annotate="background-tasks"]')).toBeTruthy();
    exit();

    expect(find('[data-annotate="background-tasks"]')?.textContent).toContain('1 background task');
  });

  it('forgets the tasks when the persistent session is ended with End', async () => {
    mountChat(persistent);
    await vi.waitFor(() => expect(ipc.started).toBe(1));
    tasks([shell]);
    line({ type: 'beckwell_live' });

    (find('[aria-label="End"]') as HTMLButtonElement).click();

    await vi.waitFor(() => expect(find('[data-annotate="background-tasks"]')).toBeNull());
  });

  it('forgets the tasks when the process exits', async () => {
    mountChat();
    await vi.waitFor(() => expect(ipc.started).toBe(1));
    firstOutput();
    tasks([shell]);

    exit();

    expect(find('[data-annotate="background-tasks"]')).toBeNull();
  });
});
