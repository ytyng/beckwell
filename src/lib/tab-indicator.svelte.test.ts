// @vitest-environment jsdom
import { flushSync, mount, unmount } from 'svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import Page from '../routes/+page.svelte';
import ChatTab from './ChatTab.svelte';

// Run from the agent's output through to the tab bar dot, mocking Tauri's IPC and ACE

// The tool panes have tests of their own (tool-panes.svelte.test.ts)
const NO_TOOL_PANES = vi.hoisted(() => ({ terminalMinWidth: 0, previewMinWidth: 0 }));
const ipc = vi.hoisted(() => ({
  listeners: new Map<string, Set<(event: { payload: unknown }) => void>>(),
  start: null as Promise<{ cwd: null }> | null,
  started: 0,
  restoreTabs: false,
  saved: [] as string[],
  aceFocus: 0,
  hidden: 0,
  panes: undefined as { columnBreakpoints: number[]; rowBreakpoints: number[] } | undefined,
  cliRequests: [] as unknown[],
  focused: true,
  notified: [] as unknown[],
  sent: [] as string[],
  notifications: undefined as { waiting: boolean; finished: boolean } | undefined,
  tabPosition: undefined as string | undefined,
  dragDrop: null as ((event: { payload: { type: string; position: { x: number; y: number }; paths?: string[] } }) => void) | null,
}));

vi.mock('@tauri-apps/api/core', () => ({
  async invoke(cmd: string, args?: { state?: string; line?: string }) {
    switch (cmd) {
      case 'reset_shells':
        return { nextTabId: 1, generation: 1 };
      case 'agent_reset':
        return { highestId: 0, generation: 1 };
      case 'project_list':
        return [];
      case 'get_targets':
        return { targets: [], error: null };
      case 'get_startup_settings':
        return { tab: null, restoreTabs: ipc.restoreTabs, panes: ipc.panes, toolPanes: NO_TOOL_PANES, notifications: ipc.notifications, tabPosition: ipc.tabPosition };
      case 'hide_app':
        ipc.hidden++;
        return null;
      case 'tab_state_save':
        ipc.saved.push(args!.state!);
        return null;
      case 'take_cli_requests':
        return ipc.cliRequests.splice(0);
      case 'agent_write':
        ipc.sent.push(args!.line!);
        return null;
      case 'notify_agent':
        ipc.notified.push(args);
        return null;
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
vi.mock('@tauri-apps/api/window', () => ({
  getCurrentWindow: () => ({
    isFocused: async () => ipc.focused,
    onDragDropEvent: async (handler: NonNullable<typeof ipc.dragDrop>) => {
      ipc.dragDrop = handler;
      return () => {};
    },
  }),
}));
vi.mock('$lib/show-window', () => ({ showWindowAfterFirstPaint: () => {} }));
vi.mock('$lib/terminal-session', () => ({
  TERMINAL_BG_COLOR: '#141414', TERMINAL_FONT_SIZE: 13,
  // The terminal pane opens by itself in a window this wide
  TerminalSession: class {
    setActive() {}
    async start() {}
    async open() {}
    async sendInput() {}
    focus() {}
    dispose() {}
  },
}));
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
  HTMLElement.prototype.scrollIntoView = () => {};
  globalThis.ResizeObserver = class {
    constructor(private readonly callback: () => void) {
      resizeCallbacks.add(callback);
    }
    observe() {}
    unobserve() {}
    disconnect() {
      resizeCallbacks.delete(this.callback);
    }
  } as unknown as typeof ResizeObserver;
});

const resizeCallbacks = new Set<() => void>();

afterEach(async () => {
  for (const component of mounted) await unmount(component);
  mounted = [];
  target.remove();
  ipc.listeners.clear();
  ipc.start = null;
  ipc.started = 0;
  ipc.restoreTabs = false;
  ipc.saved = [];
  ipc.sent = [];
  ipc.aceFocus = 0;
  ipc.hidden = 0;
  ipc.panes = undefined;
  ipc.dragDrop = null;
  ipc.cliRequests = [];
  ipc.focused = true;
  ipc.notified = [];
  ipc.notifications = undefined;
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
  it('turns light blue while background tasks run and the agent waits for a prompt', async () => {
    mounted.push(mount(Page, { target }));
    await vi.waitFor(() => expect(find('[aria-label="Tab 1, working"]')).toBeTruthy());
    firstOutput();
    await vi.waitFor(() => expect(find('[aria-label="Tab 1, ready for your next prompt"]')?.className).toContain('bg-[#3fb950]'));

    const tasks = (list: unknown[]) => line({ type: 'system', subtype: 'background_tasks_changed', tasks: list });
    tasks([{ task_id: 'b1', task_type: 'local_bash', description: 'Sleep', start_time: 0 }]);
    await vi.waitFor(() => expect(find('[aria-label="Tab 1, ready for your next prompt, background tasks running"]')?.className).toContain('bg-[#5cc8f2]'));
    tasks([]);
    await vi.waitFor(() => expect(find('[aria-label="Tab 1, ready for your next prompt"]')?.className).toContain('bg-[#3fb950]'));
  });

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

describe('notifications', () => {
  /** A tab whose agent is replying to an instruction */
  async function replying() {
    ipc.cliRequests = [{ target: 'local', mode: 'chat', agent: 'claude', message: 'go', submit: true, cwd: null, resume: null, ask_permissions: false, from_top: false, title: 'Work', summary: null }];
    mounted.push(mount(Page, { target }));
    await vi.waitFor(() => expect(find('[aria-label="Tab 1, working"]')).toBeTruthy());
    firstOutput();
    await vi.waitFor(() => expect(find('[aria-label="Stop"]')).toBeTruthy());
  }
  const finish = () => line({ type: 'result', subtype: 'success', num_turns: 1, duration_ms: 1 });
  const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

  it('tells a request and the end of the reply while the window is not in front', async () => {
    await replying();
    ipc.focused = false;

    askPermission();
    await settle();
    expect(ipc.notified).toEqual([{ tabId: 1, tabName: 'Work', attention: 'waiting' }]);

    (find('[aria-label="Allow"]') as HTMLButtonElement).click();
    flushSync();
    finish();
    await settle();
    expect(ipc.notified.slice(1)).toEqual([{ tabId: 1, tabName: 'Work', attention: 'finished' }]);
  });

  it('says nothing about a tab on screen, and tells about one behind; a click opens it', async () => {
    await replying();
    askPermission();
    await settle();
    expect(ipc.notified).toEqual([]);

    emit('menu_action', 'new_tab');
    await vi.waitFor(() => expect(target.querySelectorAll('[data-tab-id]').length).toBe(2));
    (find('[aria-label="Allow"]') as HTMLButtonElement).click();
    flushSync();
    finish();
    await settle();
    expect(ipc.notified).toEqual([{ tabId: 1, tabName: 'Work', attention: 'finished' }]);

    // Only the front tab has the background of the content
    const inFront = () => (find('[data-tab-id="1"]') as HTMLElement).style.backgroundColor !== '';
    expect(inFront()).toBe(false);
    emit('notification_clicked', 1);
    expect(inFront()).toBe(true);
    // A tab closed in the meantime
    emit('notification_clicked', 99);
    expect(inFront()).toBe(true);
  });

  it('says nothing after Stop, and follows the setting', async () => {
    ipc.notifications = { waiting: false, finished: true };
    await replying();
    ipc.focused = false;
    askPermission();
    await settle();
    expect(ipc.notified).toEqual([]);

    (find('[aria-label="Stop"]') as HTMLButtonElement).click();
    await settle();
    line({ type: 'result', subtype: 'error_during_execution', num_turns: 1, duration_ms: 1 });
    await settle();
    expect(find('[aria-label="Tab 1, ready for your next prompt"]')).toBeTruthy();
    expect(ipc.notified).toEqual([]);
  });
});

describe('file edits', () => {
  const edit = { file_path: '/work/app.ts', old_string: 'const limit = 100;', new_string: 'const limit = 500;\nconst page = 1;' };

  it('shows the change in the permission request and in the tool item, with the JSON one press away', async () => {
    mountChat();
    await vi.waitFor(() => expect(ipc.started).toBe(1));
    firstOutput();
    line({ type: 'assistant', message: { content: [{ type: 'tool_use', id: 't', name: 'Edit', input: edit }] } });
    line({ type: 'control_request', request_id: 'p', request: { subtype: 'can_use_tool', tool_name: 'Edit', input: edit } });

    const diffs = target.querySelectorAll('[data-annotate="edit-diff"]');
    expect(diffs).toHaveLength(2);
    for (const diff of diffs) {
      // The copy button copies the text of <pre>
      expect(diff.querySelector('.code-block > pre')!.textContent).toBe('- const limit = 100;\n+ const limit = 500;\n+ const page = 1;\n');
      expect(diff.textContent).toContain('/work/app.ts');
    }
    expect(find('summary')!.textContent).toMatch(/Edit\s*\/work\/app\.ts\s*\+2 -1/);

    const buttons = Array.from(target.querySelectorAll('button')).filter((button) => button.textContent === 'JSON');
    buttons.at(-1)!.click();
    flushSync();
    expect(target.querySelectorAll('[data-annotate="edit-diff"]')).toHaveLength(1);
    expect(Array.from(target.querySelectorAll('.code-block > pre')).at(-1)!.textContent).toBe(JSON.stringify(edit, null, 2));
  });

  it('shows other tools as JSON', async () => {
    mountChat();
    await vi.waitFor(() => expect(ipc.started).toBe(1));
    firstOutput();
    askPermission();
    expect(find('[data-annotate="edit-diff"]')).toBeNull();
    expect(find('.code-block > pre')!.textContent).toBe('{}');
  });
});

describe('permission rules', () => {
  const npm = { type: 'addRules', rules: [{ toolName: 'Bash', ruleContent: 'npm test *' }], behavior: 'allow', destination: 'localSettings' };
  const ask = (extra: object) =>
    line({ type: 'control_request', request_id: 'p', request: { subtype: 'can_use_tool', tool_name: 'Bash', input: { command: 'npm test' }, ...extra } });
  const answers = () => ipc.sent.map((sent) => JSON.parse(sent)).filter((sent) => sent.type === 'control_response').map((sent) => sent.response.response);

  async function open(extra: object) {
    mountChat();
    await vi.waitFor(() => expect(ipc.started).toBe(1));
    firstOutput();
    ask(extra);
  }

  it('saves the rule Claude Code suggested only from the button that shows it', async () => {
    await open({ permission_suggestions: [npm] });
    const button = find('[data-annotate="allow-remember"]') as HTMLButtonElement;
    expect(button.textContent).toBe("Allow, and don't ask again: Bash(npm test *) (this repository, .claude/settings.local.json)");
    button.click();
    flushSync();
    await vi.waitFor(() => expect(answers()).toEqual([{ behavior: 'allow', updatedInput: { command: 'npm test' }, updatedPermissions: [npm] }]));
    expect(find('[data-annotate="allow-remember"]')).toBeNull();
  });

  it('saves nothing from Allow', async () => {
    await open({ permission_suggestions: [npm] });
    (find('button[aria-label="Allow"]') as HTMLButtonElement).click();
    flushSync();
    await vi.waitFor(() => expect(answers()).toEqual([{ behavior: 'allow', updatedInput: { command: 'npm test' } }]));
  });

  it('shows no button without a suggestion, or when the administrator manages the rules', async () => {
    await open({});
    ask({ permission_suggestions: [npm], managed_rules_only: true });
    expect(target.querySelectorAll('button[aria-label="Allow"]')).toHaveLength(2);
    expect(find('[data-annotate="allow-remember"]')).toBeNull();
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
    const bar = (find('[data-annotate="tab-bar"]') as HTMLElement);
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
    const bar = (find('[data-annotate="tab-bar"]') as HTMLElement);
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
    const bar = (find('[data-annotate="tab-bar"]') as HTMLElement);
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
    const bar = (find('[data-annotate="tab-bar"]') as HTMLElement);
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
    const bar = (find('[data-annotate="tab-bar"]') as HTMLElement);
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

describe('split panes', () => {
  beforeEach(() => {
    ipc.panes ??= { columnBreakpoints: [1100], rowBreakpoints: [] };
  });
  // Sets the tab area size and fires the ResizeObserver callbacks (jsdom does no layout)
  function resizeArea(width: number, height: number) {
    for (const [key, value] of Object.entries({ clientWidth: width, clientHeight: height })) Object.defineProperty(find('[data-annotate="tab-area"]'), key, { configurable: true, value });
    const area = find('[data-annotate="tab-content"]') as HTMLElement;
    area.getBoundingClientRect = () => ({ left: 0, top: 0, right: width, bottom: height, width, height, x: 0, y: 0, toJSON: () => ({}) }) as DOMRect;
    for (const callback of resizeCallbacks) callback();
    flushSync();
  }
  const panes = () =>
    Array.from(find('[data-annotate="tab-content"]')!.querySelectorAll<HTMLElement>(':scope > .z-10')).filter((element) => element.style.visibility === 'visible');
  // Group sizes while split (the tab bar order cut at the group-start marks). [] when not split
  const groups = () => {
    const sizes: number[] = [];
    for (const tab of target.querySelectorAll('[data-tab-id].tab-grouped')) {
      if (tab.classList.contains('tab-group-first')) sizes.push(0);
      sizes[sizes.length - 1]++;
    }
    return sizes;
  };

  async function openTwo() {
    mounted.push(mount(Page, { target }));
    await vi.waitFor(() => expect(find('[data-tab-id]')).toBeTruthy());
    resizeArea(1600, 900);
    emit('menu_action', 'new_tab');
    await vi.waitFor(() => expect(target.querySelectorAll('[data-tab-id]').length).toBe(2));
    flushSync();
  }

  it('shows the two tabs of a group side by side past the column breakpoint, and one again when narrowed', async () => {
    // Arrange
    await openTwo();

    // Act
    const wide = panes().map((element) => [element.style.left, element.style.width]);
    resizeArea(900, 900);
    const narrow = panes().length;

    // Assert
    expect(wide).toEqual([
      ['0px', '800px'],
      ['800px', '800px'],
    ]);
    expect(narrow).toBe(1);
  });

  it('starts a new group at the end when the visible group is full, and shows that group', async () => {
    // Arrange
    await openTwo();

    // Act
    emit('menu_action', 'new_tab');
    await vi.waitFor(() => expect(target.querySelectorAll('[data-tab-id]').length).toBe(3));
    flushSync();

    // Assert
    expect(groups()).toEqual([2, 1]);
    expect(find('[data-tab-id].tab-group-visible')).toBe(target.querySelectorAll('[data-tab-id]')[2]);
    expect(panes()).toHaveLength(1);
    expect(find('[data-annotate="empty-pane"]')).toBeTruthy();
  });

  it('opens a new tab in the visible group when an empty pane is clicked', async () => {
    // Arrange
    await openTwo();
    emit('menu_action', 'new_tab');
    await vi.waitFor(() => expect(groups()).toEqual([2, 1]));
    const empty = find('[data-annotate="empty-pane"]') as HTMLElement;

    // Act
    empty.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, button: 0, clientX: 1200, clientY: 100 }));
    empty.click();
    await vi.waitFor(() => expect(target.querySelectorAll('[data-tab-id]').length).toBe(4));
    flushSync();

    // Assert
    expect(groups()).toEqual([2, 2]);
    expect(find('[data-annotate="empty-pane"]')).toBeNull();
  });

  // jsdom's navigator.platform is not a Mac, so this is the Windows Alt+arrow
  it('moves the focus to the next pane with Alt+arrow (Cmd+Option on macOS) only while split', async () => {
    // Arrange
    await openTwo();
    const [chat, launcher] = Array.from(target.querySelectorAll<HTMLElement>('[data-tab-id]'));
    const isActive = (tab: HTMLElement) => tab.style.backgroundColor !== '';
    const press = (key: string) => {
      const event = new KeyboardEvent('keydown', { key, altKey: true, bubbles: true, cancelable: true });
      window.dispatchEvent(event);
      flushSync();
      return event.defaultPrevented;
    };

    // Act
    const tookLeft = press('ArrowLeft');
    const chatActive = isActive(chat) && !isActive(launcher);
    press('ArrowRight');
    const launcherActive = isActive(launcher) && !isActive(chat);
    resizeArea(900, 900);
    const tookWhenSingle = press('ArrowLeft');

    // Assert
    expect(tookLeft).toBe(true);
    expect(chatActive).toBe(true);
    expect(launcherActive).toBe(true);
    expect(tookWhenSingle).toBe(false);
  });

  it('focuses the pane that is pressed', async () => {
    // Arrange
    await openTwo();
    const [chat] = Array.from(target.querySelectorAll<HTMLElement>('[data-tab-id]'));
    expect(chat.style.backgroundColor).toBe('');

    // Act
    find('[data-annotate="tab-content"]')!.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, button: 0, clientX: 100, clientY: 100 }));
    flushSync();

    // Assert
    expect(chat.style.backgroundColor).not.toBe('');
  });

  it('puts the tab opened from a new tab screen in the same place and group', async () => {
    // Arrange
    await openTwo();
    emit('menu_action', 'new_tab');
    await vi.waitFor(() => expect(groups()).toEqual([2, 1]));
    const screens = () => Array.from(target.querySelectorAll<HTMLElement>('div[role="group"][aria-label="New tab"]'));
    const launcher = screens().find((element) => element.style.visibility === 'visible')!;

    // Act (Enter does nothing until the target list has loaded, so press it until the tab opens)
    await vi.waitFor(() => {
      launcher.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }));
      flushSync();
      expect(screens()).toHaveLength(1);
    });

    // Assert
    expect(groups()).toEqual([2, 1]);
  });

  async function threeInTwoGroups() {
    await openTwo();
    emit('menu_action', 'new_tab');
    await vi.waitFor(() => expect(groups()).toEqual([2, 1]));
  }
  const tabsInBar = () => Array.from(target.querySelectorAll<HTMLElement>('[data-tab-id]'));
  const isActiveTab = (tab: HTMLElement) => tab.style.backgroundColor !== '';
  // Focuses the empty pane on the right (while the group with only the third tab is visible)
  function focusEmptyPane() {
    find('[data-annotate="tab-content"]')!.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, button: 0, clientX: 1200, clientY: 100 }));
    flushSync();
  }

  it('regroups in bar order when the pane count changes, keeping the focused tab, and ignores a zero size', async () => {
    // Arrange
    await threeInTwoGroups();
    const third = tabsInBar()[2];

    // Act
    resizeArea(0, 0);
    const afterZero = groups();
    resizeArea(900, 900);
    const single = groups().length;
    emit('menu_action', 'new_tab');
    await vi.waitFor(() => expect(tabsInBar()).toHaveLength(4));
    tabsInBar()[2].querySelector('button')!.click();
    resizeArea(1600, 900);

    // Assert (one tab per group with a single pane; back at two panes, two at a time in bar order)
    expect(afterZero).toEqual([2, 1]);
    expect(single).toBe(0);
    expect(groups()).toEqual([2, 2]);
    expect(isActiveTab(tabsInBar()[2])).toBe(true);
    expect(tabsInBar()[2].dataset.tabId).toBe(third.dataset.tabId);
  });

  it('does not hide the app on Cmd+W while an empty pane has the focus', async () => {
    // Arrange
    await threeInTwoGroups();
    focusEmptyPane();

    // Act
    emit('menu_action', 'close_tab');

    // Assert
    expect(ipc.hidden).toBe(0);
    expect(tabsInBar()).toHaveLength(3);
    expect(tabsInBar().some(isActiveTab)).toBe(false);
  });

  it('follows the dragged tab when it was the last one of the group whose empty pane had the focus', async () => {
    // Arrange
    await threeInTwoGroups();
    focusEmptyPane();
    const [first, , third] = tabsInBar();
    const bar = find('[data-annotate="tab-bar"]') as HTMLElement;
    const box = (left: number, width: number) => ({ left, right: left + width, top: 0, bottom: 32, width, height: 32 }) as DOMRect;
    bar.getBoundingClientRect = () => box(0, 400);
    first.getBoundingClientRect = () => box(0, 100);
    tabsInBar()[1].getBoundingClientRect = () => box(100, 100);
    third.getBoundingClientRect = () => box(200, 100);
    bar.setPointerCapture = () => {};
    bar.hasPointerCapture = () => false;
    const pointer = (type: string, at: EventTarget, x: number, buttons = 1) =>
      at.dispatchEvent(new PointerEvent(type, { bubbles: true, button: 0, buttons, isPrimary: true, pointerId: 1, clientX: x, clientY: 10 }));

    // Act
    pointer('pointerdown', third.querySelector('button')!, 250);
    pointer('pointermove', window, 20);
    pointer('pointerup', window, 20, 0);
    flushSync();

    // Assert (it went to the front of a full group, so the overflow starts a new group to its right)
    const moved = tabsInBar()[0];
    expect(groups()).toEqual([2, 1]);
    expect(moved.dataset.tabId).toBe(third.dataset.tabId);
    expect(isActiveTab(moved)).toBe(true);
    expect(find('[data-tab-id].tab-group-visible')).toBe(moved);
  });

  it('focuses the pane of the element a file is dropped on, but not while the file is only dragged over', async () => {
    // Arrange
    await openTwo();
    const [chat] = tabsInBar();
    // The element at the drop position is inside the left chat tab (the position is in the right pane, but it was dropped on an element sticking out)
    const inside = find('[data-annotate="tab-content"]')!.querySelector('.z-10')!;
    document.elementFromPoint = () => inside;
    expect(isActiveTab(chat)).toBe(false);

    // Act
    ipc.dragDrop!({ payload: { type: 'over', position: { x: 1200, y: 100 } } });
    flushSync();
    const afterOver = isActiveTab(chat);
    ipc.dragDrop!({ payload: { type: 'drop', position: { x: 1200, y: 100 }, paths: [] } });
    flushSync();

    // Assert
    expect(afterOver).toBe(false);
    expect(isActiveTab(chat)).toBe(true);
  });

  it('keeps the focused pane when a file is dropped on the shared input area, wherever it sits', async () => {
    // Arrange: when a pane is lower than the input area, the input area overlaps another pane's position (dropped here at the left pane's position)
    await openTwo();
    const [chat, launcher] = tabsInBar();
    const editorArea = find('[data-annotate="tab-content"]')!.querySelector<HTMLElement>(':scope > .border-t:not([data-input-area-of])')!;
    document.elementFromPoint = () => editorArea;

    // Act
    ipc.dragDrop!({ payload: { type: 'drop', position: { x: 100, y: 100 }, paths: [] } });
    flushSync();

    // Assert
    expect(isActiveTab(launcher)).toBe(true);
    expect(isActiveTab(chat)).toBe(false);
  });

  it('focuses the pane of the element that is pressed, even where it sticks out into another pane', async () => {
    // Arrange: press the left chat tab's element at the right pane's position, and the shared input area at the left pane's position
    await openTwo();
    const [chat, launcher] = tabsInBar();
    const content = find('[data-annotate="tab-content"]')!;
    const insideChat = content.querySelector(':scope > .z-10')!;
    const editorArea = content.querySelector(':scope > .border-t:not([data-input-area-of])')!;
    const press = (at: Element, x: number) => {
      at.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, button: 0, clientX: x, clientY: 100 }));
      flushSync();
    };

    // Act
    press(editorArea, 100);
    const launcherKept = isActiveTab(launcher);
    press(insideChat, 1200);

    // Assert
    expect(launcherKept).toBe(true);
    expect(isActiveTab(chat)).toBe(true);
  });

  it('raises the focused pane above the others only while split', async () => {
    // Arrange
    await openTwo();
    const [chat] = tabsInBar();
    const content = find('[data-annotate="tab-content"]')!;
    const chatRoot = content.querySelector<HTMLElement>(':scope > .z-10')!;

    // Act
    chat.querySelector('button')!.click();
    flushSync();
    const raisedWhenSplit = chatRoot.style.zIndex;
    resizeArea(900, 900);
    const raisedWhenSingle = chatRoot.style.zIndex;

    // Assert
    expect(raisedWhenSplit).toBe('25');
    expect(raisedWhenSingle).toBe('');
  });

  it('keeps the focused pane when a file is dropped on something outside the tab area (an editor popup under the body)', async () => {
    // Arrange
    await openTwo();
    const [chat, launcher] = tabsInBar();
    const popup = document.createElement('div');
    document.body.append(popup);
    document.elementFromPoint = () => popup;

    // Act
    ipc.dragDrop!({ payload: { type: 'drop', position: { x: 100, y: 100 }, paths: [] } });
    flushSync();

    // Assert
    popup.remove();
    expect(isActiveTab(launcher)).toBe(true);
    expect(isActiveTab(chat)).toBe(false);
  });

  it('keeps the tab bar elements when the tabs are regrouped (a name being edited keeps its text and caret)', async () => {
    // Arrange
    await threeInTwoGroups();
    const before = tabsInBar();
    before[0].querySelector('button')!.dispatchEvent(new MouseEvent('dblclick', { bubbles: true }));
    flushSync();
    const input = find('[aria-label="Tab name"]') as HTMLInputElement;
    input.value = 'abcd';
    input.dispatchEvent(new Event('input', { bubbles: true }));
    input.setSelectionRange(3, 3);

    // Act
    resizeArea(900, 900);

    // Assert
    expect(tabsInBar()).toEqual(before);
    expect(find('[aria-label="Tab name"]')).toBe(input);
    expect(input.selectionStart).toBe(3);
  });

  it('keeps the waiting tab red in the visible group', async () => {
    // Arrange
    await openTwo();
    const [chat] = tabsInBar();

    // Act
    const inPaneBefore = chat.classList.contains('tab-in-pane');
    askPermission();
    const inPaneWaiting = chat.classList.contains('tab-in-pane');

    // Assert
    expect(inPaneBefore).toBe(true);
    expect(inPaneWaiting).toBe(false);
  });

  it('focuses the pane whose element got the focus with the Tab key', async () => {
    // Arrange
    await openTwo();
    const [chat] = tabsInBar();
    const field = document.createElement('input');
    field.getBoundingClientRect = () => ({ left: 100, top: 100, right: 200, bottom: 120, width: 100, height: 20, x: 100, y: 100, toJSON: () => ({}) }) as DOMRect;
    find('[data-annotate="tab-content"]')!.querySelector('.z-10')!.append(field);
    expect(isActiveTab(chat)).toBe(false);

    // Act
    field.focus();
    flushSync();

    // Assert
    expect(isActiveTab(chat)).toBe(true);
    expect(document.activeElement).toBe(field);
  });

  it('decides the pane of a focused element by the tab that contains it, even when it sticks out into another pane', async () => {
    // Arrange
    await openTwo();
    const [chat] = tabsInBar();
    const field = document.createElement('input');
    // Its center is in the right pane (the new tab screen), but the element is inside the left chat tab
    field.getBoundingClientRect = () => ({ left: 700, top: 100, right: 1500, bottom: 120, width: 800, height: 20, x: 700, y: 100, toJSON: () => ({}) }) as DOMRect;
    find('[data-annotate="tab-content"]')!.querySelector('.z-10')!.append(field);
    expect(isActiveTab(chat)).toBe(false);

    // Act
    field.focus();
    flushSync();

    // Assert
    expect(isActiveTab(chat)).toBe(true);
  });

  it('puts the focus back on the focused empty pane after a drag elsewhere', async () => {
    // Arrange
    await threeInTwoGroups();
    focusEmptyPane();
    await vi.waitFor(() => expect(document.activeElement?.getAttribute('data-annotate')).toBe('empty-pane'));
    const [first, second] = tabsInBar();
    const bar = find('[data-annotate="tab-bar"]') as HTMLElement;
    const box = (left: number, width: number) => ({ left, right: left + width, top: 0, bottom: 32, width, height: 32 }) as DOMRect;
    bar.getBoundingClientRect = () => box(0, 400);
    first.getBoundingClientRect = () => box(0, 100);
    second.getBoundingClientRect = () => box(100, 100);
    tabsInBar()[2].getBoundingClientRect = () => box(200, 100);
    bar.setPointerCapture = () => {};
    bar.hasPointerCapture = () => false;
    const pointer = (type: string, at: EventTarget, x: number, buttons = 1) =>
      at.dispatchEvent(new PointerEvent(type, { bubbles: true, button: 0, buttons, isPrimary: true, pointerId: 1, clientX: x, clientY: 10 }));

    // Act (reorder within another group; WebKit drops the focus to the body on the press)
    pointer('pointerdown', first.querySelector('button')!, 50);
    (document.activeElement as HTMLElement).blur();
    pointer('pointermove', window, 190);
    pointer('pointerup', window, 190, 0);
    flushSync();

    // Assert
    expect(groups()).toEqual([2, 1]);
    expect(document.activeElement?.getAttribute('data-annotate')).toBe('empty-pane');
  });

  it('brings the tab dragged into the focused empty pane to the front', async () => {
    // Arrange
    await threeInTwoGroups();
    focusEmptyPane();
    const [first, second, third] = tabsInBar();
    const bar = find('[data-annotate="tab-bar"]') as HTMLElement;
    const box = (left: number, width: number) => ({ left, right: left + width, top: 0, bottom: 32, width, height: 32 }) as DOMRect;
    bar.getBoundingClientRect = () => box(0, 400);
    first.getBoundingClientRect = () => box(0, 100);
    second.getBoundingClientRect = () => box(100, 100);
    third.getBoundingClientRect = () => box(200, 100);
    bar.setPointerCapture = () => {};
    bar.hasPointerCapture = () => false;
    const pointer = (type: string, at: EventTarget, x: number, buttons = 1) =>
      at.dispatchEvent(new PointerEvent(type, { bubbles: true, button: 0, buttons, isPrimary: true, pointerId: 1, clientX: x, clientY: 10 }));

    // Act (the first tab after the third = into the visible group's empty pane)
    pointer('pointerdown', first.querySelector('button')!, 50);
    pointer('pointermove', window, 290);
    pointer('pointerup', window, 290, 0);
    flushSync();

    // Assert
    const moved = tabsInBar()[2];
    expect(groups()).toEqual([1, 2]);
    expect(moved.dataset.tabId).toBe(first.dataset.tabId);
    expect(isActiveTab(moved)).toBe(true);
  });

  it('shows the tab that moves into the closed tab\'s place in a group of three (2 x 2)', async () => {
    // Arrange
    ipc.panes = { columnBreakpoints: [1100], rowBreakpoints: [800] };
    await openTwo();
    emit('menu_action', 'new_tab');
    await vi.waitFor(() => expect(groups()).toEqual([3]));
    tabsInBar()[1].querySelector('button')!.click();
    flushSync();
    const third = tabsInBar()[2];

    // Act
    (tabsInBar()[1].querySelector('[aria-label="Close tab"]') as HTMLButtonElement).click();
    flushSync();

    // Assert
    expect(groups()).toEqual([2]);
    expect(isActiveTab(third)).toBe(true);
  });

  it('shows the next tab of the same group in the closed tab\'s place', async () => {
    // Arrange
    await threeInTwoGroups();
    tabsInBar()[0].querySelector('button')!.click();
    flushSync();
    const [first, second] = tabsInBar();

    // Act
    (first.querySelector('[aria-label="Close tab"]') as HTMLButtonElement).click();
    flushSync();

    // Assert
    expect(isActiveTab(second)).toBe(true);
    expect(groups()).toEqual([1, 1]);
  });

  it('shifts the rest of the group to the top left when a tab in it is closed, keeping the focused tab', async () => {
    // Arrange
    await openTwo();
    const [chat, launcher] = Array.from(target.querySelectorAll<HTMLElement>('[data-tab-id]'));

    // Act
    (chat.querySelector('[aria-label="Close tab"]') as HTMLButtonElement).click();
    flushSync();

    // Assert
    expect(target.querySelectorAll('[data-tab-id]')).toHaveLength(1);
    expect(launcher.style.backgroundColor).not.toBe('');
    expect(panes().map((element) => element.style.left)).toEqual(['0px']);
    expect(find('[data-annotate="empty-pane"]')).toBeTruthy();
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
    const bar = (find('[data-annotate="tab-bar"]') as HTMLElement);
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

describe('tab bar position', () => {
  afterEach(() => {
    ipc.tabPosition = undefined;
    vi.unstubAllGlobals();
  });

  it('moves to the left when the tabs no longer fit, and back, with the same tab elements', async () => {
    // Arrange: 332px holds 3 tabs on the top
    ipc.tabPosition = 'responsive';
    vi.stubGlobal('innerWidth', 332);
    mounted.push(mount(Page, { target }));
    await vi.waitFor(() => expect(find('[data-tab-id]')).toBeTruthy());
    const first = find('[data-tab-id]');
    const side = () => (find('.tab-bar-left') ? 'left' : 'top');
    const count = async (change: string, expected: number) => {
      emit('menu_action', change);
      await vi.waitFor(() => expect(target.querySelectorAll('[data-tab-id]').length).toBe(expected));
      flushSync();
      return side();
    };

    // Act
    const opened = [await count('new_tab', 2), await count('new_tab', 3), await count('new_tab', 4)];
    const closed = [await count('close_tab', 3), await count('close_tab', 2)];

    // Assert
    expect(opened).toEqual(['top', 'top', 'left']);
    expect(closed).toEqual(['left', 'top']);
    expect(find('[data-tab-id]')).toBe(first);
  });
});
