// @vitest-environment jsdom
import { flushSync, mount, unmount } from 'svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import Page from '../routes/+page.svelte';

// The tool panes through the page, with Tauri's IPC, xterm and ACE mocked. The startup tab is a project tab of Claude

const ipc = vi.hoisted(() => ({
  listeners: new Map<string, Set<(event: { payload: unknown }) => void>>(),
  calls: [] as { cmd: string; args: any }[],
  typed: [] as string[],
  tab: null as unknown,
  toolPanes: {} as Record<string, number>,
  targets: [] as unknown[],
  projects: [] as unknown[],
}));

vi.mock('@tauri-apps/api/core', () => ({
  async invoke(cmd: string, args?: any) {
    ipc.calls.push({ cmd, args });
    switch (cmd) {
      case 'reset_shells':
        return { nextTabId: 1, generation: 1 };
      case 'agent_reset':
        return { highestId: 0, generation: 1 };
      case 'get_targets':
        return { targets: ipc.targets, error: null };
      case 'get_startup_settings':
        return { tab: ipc.tab, restoreTabs: false, toolPanes: ipc.toolPanes };
      case 'projects_prepare':
        return '/projects';
      case 'agent_start':
        return { cwd: args.cwd || '/home/me/work' };
      case 'project_files':
        if (args.folder && args.path === '') return [{ name: 'src', directory: true, size: 0, modified: 1 }, { name: 'README.md', directory: false, size: 1, modified: 1 }];
        return [{ name: 'PROJECT.md', directory: false, size: 1, modified: 1 }, { name: 'b.md', directory: false, size: 1, modified: 1 }];
      case 'project_file_read':
        return new TextEncoder().encode('# Title').buffer;
      case 'project_path':
        return `/projects/it's/${args.path}`;
      case 'project_list':
        return ipc.projects;
      case 'take_cli_requests':
        return [];
      case 'session_summaries_load':
        return {};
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
    ipc.listeners.set(name, (ipc.listeners.get(name) ?? new Set()).add(fn));
    return () => ipc.listeners.get(name)?.delete(fn);
  },
}));
vi.mock('@tauri-apps/api/window', () => ({ getCurrentWindow: () => ({ isFocused: async () => true, onDragDropEvent: async () => () => {} }) }));
vi.mock('$lib/show-window', () => ({ showWindowAfterFirstPaint: () => {} }));
vi.mock('$lib/terminal-session', () => ({
  TERMINAL_BG_COLOR: '#141414', TERMINAL_FONT_SIZE: 13,
  TerminalSession: class {
    setActive() {}
    async start() {
      ipc.calls.push({ cmd: 'start_shell', args: {} });
    }
    async open() {}
    async sendInput(text: string) {
      ipc.typed.push(text);
    }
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
let page: Record<string, unknown>;
const resizeCallbacks = new Set<() => void>();
const firstWidth = window.innerWidth;

beforeEach(() => {
  target = document.createElement('div');
  document.body.append(target);
  window.localStorage.clear();
  ipc.calls = [];
  ipc.typed = [];
  ipc.targets = [];
  ipc.tab = null;
  ipc.projects = [];
  ipc.toolPanes = { terminalMinWidth: 1200, previewMinWidth: 1200 };
  HTMLElement.prototype.scrollTo = () => {};
  HTMLElement.prototype.scrollIntoView = () => {};
  HTMLElement.prototype.setPointerCapture = () => {};
  HTMLElement.prototype.releasePointerCapture = () => {};
  HTMLElement.prototype.hasPointerCapture = () => true;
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

afterEach(async () => {
  await unmount(page);
  target.remove();
  ipc.listeners.clear();
  window.innerWidth = firstWidth;
});

const find = (selector: string) => target.querySelector<HTMLElement>(selector);
const pane = (id: string) => find(`[data-tool-pane="${id}"]`);
const shown = () => [...target.querySelectorAll<HTMLElement>('[data-tool-pane]')].filter((p) => p.style.visibility === 'visible').map((p) => p.dataset.toolPane);
const press = (id: string) => (find(`[data-annotate="tool-${id}"]`)!.click(), flushSync());
const menu = (action: string) => (ipc.listeners.get('menu_action')!.forEach((fn) => fn({ payload: action })), flushSync());
const settle = () => new Promise((resolve) => setTimeout(resolve, 20));
const of = (cmd: string) => ipc.calls.filter((call) => call.cmd === cmd).map((call) => call.args);
const eventually = (check: () => void) => vi.waitFor(() => (flushSync(), check()));
const button = (label: string, within: ParentNode = target) => [...within.querySelectorAll('button')].find((b) => b.textContent!.trim().startsWith(label))!;

function resizeTo(width: number, height = 800) {
  window.innerWidth = width;
  for (const [key, value] of Object.entries({ clientWidth: width, clientHeight: height })) Object.defineProperty(find('[data-annotate="tab-area"]'), key, { configurable: true, value });
  window.dispatchEvent(new Event('resize'));
  for (const callback of resizeCallbacks) callback();
  flushSync();
}

async function open(width: number) {
  page = mount(Page, { target });
  await vi.waitFor(() => expect(of('agent_start')).toHaveLength(1));
  await eventually(() => expect(find('[data-annotate="tool-files"]')).not.toBeNull());
  resizeTo(width);
}

const pointer = (type: string, x: number, y: number) => Object.assign(new MouseEvent(type, { bubbles: true, button: 0, clientX: x, clientY: y }), { pointerId: 1, isPrimary: true });
function drag(handle: HTMLElement, from: [number, number], to: [number, number], end = 'pointerup') {
  for (const [type, [x, y]] of [['pointerdown', from], ['pointermove', to], [end, to]] as const) handle.dispatchEvent(pointer(type, x, y));
  flushSync();
}

describe('tool panes', () => {
  it('opens only the terminal when the window gets wider than the width, and closes nothing when it gets narrower', async () => {
    await open(900);
    expect(shown()).toEqual([]);
    resizeTo(1200);
    expect(shown()).toEqual([]);
    expect(of('start_shell')).toEqual([]);

    resizeTo(1201);
    await eventually(() => expect(shown()).toEqual(['terminal']));
    resizeTo(2400);
    expect(shown()).toEqual(['terminal']);
    resizeTo(900);
    expect(shown()).toEqual(['terminal']);
  });

  it('leaves the panes alone when one is already open', async () => {
    await open(900);
    press('files');
    await eventually(() => expect(shown()).toEqual(['files']));
    expect(find('[data-annotate="tool-files"]')!.getAttribute('aria-pressed')).toBe('true');
    resizeTo(1600);
    expect(shown()).toEqual(['files']);
  });

  it('keeps the terminal closed in a wide window, until the window gets wider again', async () => {
    await open(900);
    resizeTo(1300);
    await eventually(() => expect(shown()).toEqual(['terminal']));
    press('terminal');
    resizeTo(1600);
    expect(shown()).toEqual([]);
    resizeTo(1000);
    resizeTo(1300);
    expect(shown()).toEqual(['terminal']);
  });

  it('shows and hides the terminal from the menu, keeping its shell', async () => {
    await open(900);
    menu('toggle_terminal');
    await eventually(() => expect(of('start_shell')).toHaveLength(1));
    expect(shown()).toEqual(['terminal']);
    menu('toggle_terminal');
    expect(shown()).toEqual([]);
    // A shell is ended and started only after some promises
    await settle();
    expect(of('close_shell')).toEqual([]);
    menu('toggle_terminal');
    expect(shown()).toEqual(['terminal']);
    await settle();
    expect(of('start_shell')).toHaveLength(1);
  });

  it('ignores the menu item behind a dialog', async () => {
    await open(900);
    menu('open_about');
    menu('toggle_terminal');
    expect(shown()).toEqual([]);
    menu('close_tab');
    menu('toggle_terminal');
    expect(shown()).toEqual(['terminal']);
  });

  it.each([
    ['MacIntel', { metaKey: true }, { ctrlKey: true }],
    ['Win32', { ctrlKey: true, shiftKey: true }, { ctrlKey: true }],
  ])('leaves its key to the menu on %s, once while it is held', async (platform, keys, shellKeys) => {
    const spy = vi.spyOn(navigator, 'platform', 'get').mockReturnValue(platform);
    await open(900);
    const reached = vi.fn();
    target.addEventListener('keydown', reached);
    const type = (init: KeyboardEventInit) => {
      const event = new KeyboardEvent('keydown', { key: 'd', bubbles: true, cancelable: true, ...init });
      target.dispatchEvent(event);
      return event.defaultPrevented;
    };
    expect(type(keys)).toBe(false);
    expect(type({ ...keys, repeat: true })).toBe(true);
    expect(reached).not.toHaveBeenCalled();
    // The end of input in a shell
    type(shellKeys);
    expect(reached).toHaveBeenCalledTimes(1);
    spy.mockRestore();
  });

  it('opens nothing by itself in a window that is wide from the start', async () => {
    window.innerWidth = 1600;
    await open(1600);
    expect(shown()).toEqual([]);
    expect(of('start_shell')).toEqual([]);
  });

  it('shares the area out without a gap: chat, bar, pane', async () => {
    await open(900);
    press('files');
    await eventually(() => expect(pane('files')).not.toBeNull());
    const box = pane('files')!.style;
    const chat = find('[data-annotate="tab-content"] > .z-10')!.style;
    expect(parseFloat(chat.width) + 5).toBeCloseTo(parseFloat(box.left));
    expect(parseFloat(box.left) + parseFloat(box.width)).toBeCloseTo(900);
  });

  it('resizes by dragging the bar, and Esc puts it back', async () => {
    await open(900);
    press('files');
    await eventually(() => expect(pane('files')).not.toBeNull());
    const width = () => parseFloat(pane('files')!.style.width);
    const before = width();
    drag(find('[data-pane-divider="column"]')!, [600, 10], [500, 10]);
    expect(width()).toBeCloseTo(before + 100);
    expect(window.localStorage.getItem('beckwell:tool-pane-layout')).not.toBeNull();

    const bar = find('[data-pane-divider="column"]')!;
    bar.dispatchEvent(pointer('pointerdown', 500, 10));
    bar.dispatchEvent(pointer('pointermove', 450, 10));
    // It repeats while it is held, and must not reach the chat until the release
    const reached = vi.fn();
    target.addEventListener('keydown', reached);
    const escape = () => bar.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    escape();
    escape();
    bar.dispatchEvent(pointer('pointermove', 400, 10));
    flushSync();
    expect(width()).toBeCloseTo(before + 100);
    expect(reached).not.toHaveBeenCalled();
    bar.dispatchEvent(pointer('pointerup', 400, 10));
    escape();
    expect(reached).toHaveBeenCalledTimes(1);
    expect(width()).toBeCloseTo(before + 100);
  });

  it('moves a pane below another one by dragging its header', async () => {
    await open(1000);
    press('files');
    press('terminal');
    await eventually(() => expect(shown()).toEqual(['files', 'terminal']));
    const header = pane('terminal')!.querySelector('header')!;
    const files = pane('files')!.style;
    const [x, y] = [parseFloat(files.left) + parseFloat(files.width) / 2, 700];
    drag(header, [950, 10], [x, y]);
    expect(pane('terminal')!.style.left).toBe(pane('files')!.style.left);
    expect(parseFloat(pane('terminal')!.style.top)).toBeGreaterThan(300);
    expect(find('[data-pane-divider="row"]')).not.toBeNull();
    expect(find('[data-annotate="pane-drop"]')).toBeNull();
  });

  it('shows the files of the folder the agent works in, in a chat that is not a project', async () => {
    ipc.tab = { target: 'local', mode: 'chat', agent: 'claude', project: false };
    await open(900);
    press('files');
    await eventually(() => expect(button('src/')).toBeTruthy());
    expect(of('project_files').at(-1)).toEqual({ target: 'local', folder: '/home/me/work', path: '' });
    button('README.md').click();
    await vi.waitFor(() => expect(of('open_preview_window')).toEqual([{ target: 'local', folder: '/home/me/work', path: 'README.md' }]));

    button('src/').click();
    await eventually(() => expect(button('b.md')).toBeTruthy());
    expect(of('project_files').at(-1)).toMatchObject({ path: 'src' });
    resizeTo(1200);
    button('b.md').click();
    await eventually(() => expect(pane('preview')?.querySelector('h1')?.textContent).toBe('Title'));
    expect(of('project_file_read').at(-1)).toEqual({ target: 'local', folder: '/home/me/work', path: 'src/b.md' });
    button('work', pane('files')!).click();
    await eventually(() => expect(button('src/')).toBeTruthy());
  });

  it('opens a file in a window of its own when this one is narrow, and in a pane when it is wide', async () => {
    await open(900);
    press('files');
    await eventually(() => expect(button('PROJECT.md')).toBeTruthy());
    button('PROJECT.md').click();
    await vi.waitFor(() => expect(of('open_preview_window')).toEqual([{ target: 'local', folder: null, path: 'PROJECT.md' }]));
    expect(shown()).toEqual(['files']);

    resizeTo(1200);
    button('PROJECT.md').click();
    await eventually(() => expect(pane('preview')?.querySelector('h1')?.textContent).toBe('Title'));
    expect(of('open_preview_window')).toHaveLength(1);
    // A narrower window does not close it
    resizeTo(900);
    expect(shown()).toEqual(['files', 'preview']);
  });

  it('asks before another file takes the place of unsaved edits, and before the tab is closed', async () => {
    await open(1200);
    press('files');
    await eventually(() => expect(button('PROJECT.md')).toBeTruthy());
    button('PROJECT.md').click();
    await eventually(() => expect(button('Edit')).toBeTruthy());
    button('Edit').click();
    flushSync();
    const view = (find('.cm-content') as any).cmTile.view;
    view.dispatch({ changes: { from: 0, insert: 'mine ' } });
    flushSync();

    button('b.md').click();
    await eventually(() => expect(find('[data-annotate="unsaved-edits"]')).not.toBeNull());
    button('Keep editing').click();
    flushSync();
    expect(pane('preview')!.textContent).toContain('PROJECT.md');

    // Closing the tab asks too, also while the pane is hidden
    press('preview');
    for (const listener of ipc.listeners.get('menu_action') ?? []) listener({ payload: 'close_tab' });
    await eventually(() => expect(find('[data-annotate="unsaved-edits"]')).not.toBeNull());
    expect(shown()).toContain('preview');
    button('Discard', find('[data-annotate="unsaved-edits"]')!).click();
    await eventually(() => expect(pane('preview')).toBeNull());
  });

  it("does not give up a tab for a session of an agent its target does not have", async () => {
    ipc.projects = [{ project: 'p-1', title: 'Theirs', status: 'active', updatedAt: '2026-02-01T00:00:00Z', sessions: [{ agent: 'codex', sessionId: 't-old' }] }];
    ipc.targets = [{ name: 'local', kind: 'local', agents: ['claude'] }];
    await open(900);
    await vi.waitFor(() => expect(of('agent_write').length).toBeGreaterThan(0));
    const line = JSON.stringify({ type: 'control_response', response: { subtype: 'success', request_id: 'initialize', response: {} } });
    for (const listener of ipc.listeners.get('agent_event') ?? []) listener({ payload: { id: of('agent_start')[0].id, line } });
    await eventually(() => expect(find('[data-row] button')).not.toBeNull());
    find('[data-row] button')!.click();
    await eventually(() => expect(target.textContent).toContain('Codex is not available on local'));
    expect(of('agent_start')).toHaveLength(1);

    ipc.targets = [{ name: 'local', kind: 'local', agents: ['claude', 'codex'] }];
    find('[data-row] button')!.click();
    await vi.waitFor(() => expect(of('agent_start')).toHaveLength(2));
    expect(of('agent_start')[1]).toMatchObject({ agent: 'codex' });
  });

  it('types a quoted path into the terminal, without running it', async () => {
    await open(900);
    press('files');
    await eventually(() => expect(button('PROJECT.md')).toBeTruthy());
    button('PROJECT.md').dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, clientX: 5, clientY: 5 }));
    flushSync();
    button('Type Path into Terminal').click();
    await eventually(() => expect(ipc.typed).toHaveLength(1));
    expect(ipc.typed[0].trim()).toBe(`'/projects/it'\\''s/PROJECT.md'`);
    expect(ipc.typed[0]).not.toMatch(/[\r\n]/);
    expect(shown()).toContain('terminal');
  });
});
