// @vitest-environment jsdom
import { flushSync, mount, unmount } from 'svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import Page from '../routes/+page.svelte';
import ChatTab from './ChatTab.svelte';

// エージェントの出力からタブバーの丸までを、Tauri の IPC と ACE をモックして通す

const ipc = vi.hoisted(() => ({
  listeners: new Map<string, Set<(event: { payload: unknown }) => void>>(),
  start: null as Promise<{ cwd: null }> | null,
  started: 0,
}));

vi.mock('@tauri-apps/api/core', () => ({
  async invoke(cmd: string) {
    switch (cmd) {
      case 'reset_shells':
        return { nextTabId: 1, generation: 1 };
      case 'agent_reset':
        return { highestId: 0, generation: 1 };
      case 'get_targets':
        return { targets: [], error: null };
      case 'get_startup_settings':
        return { tab: null, restoreTabs: false };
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
      setOptions: noop, setSession: noop, setValue: noop, focus: noop, destroy: noop,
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

/** チャットタブだけを出し、最後に知らせた状態を返す関数を返す */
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
