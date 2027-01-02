// @vitest-environment jsdom
import { flushSync, mount, unmount } from 'svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import Page from '../../routes/+page.svelte';

// From the main session's tool call to the sub-agent's tab and the report back, through the page, with Tauri's IPC and ACE mocked

const ipc = vi.hoisted(() => ({
  listeners: new Map<string, Set<(event: { payload: unknown }) => void>>(),
  calls: [] as { cmd: string; args: any }[],
  state: null as string | null,
  allowed: true,
  cliRequests: [] as unknown[],
}));

vi.mock('@tauri-apps/api/core', () => ({
  async invoke(cmd: string, args?: any) {
    ipc.calls.push({ cmd, args });
    switch (cmd) {
      case 'reset_shells':
        return { nextTabId: 1, generation: 1 };
      case 'agent_reset':
        return { highestId: 0, generation: 1 };
      case 'project_list':
        return [];
      case 'get_targets':
        return { targets: [{ name: 'local', kind: 'local', agents: ['claude', 'codex', 'opencode'], skipPermissions: false }, { name: 'server', kind: 'ssh', agents: ['claude', 'codex'], skipPermissions: true }], error: null };
      case 'get_startup_settings':
        return { tab: null, restoreTabs: true };
      case 'tab_state_load':
        return ipc.state;
      case 'take_cli_requests':
        return ipc.cliRequests.splice(0);
      case 'session_summaries_load':
        return {};
      case 'projects_prepare':
        return '/projects';
      case 'project_workplace':
        return { cwd: args.cwd ?? '/projects/20261231-x', tree: args.cwd ?? '/projects/20261231-x', maxSubagents: 4, confirm: 'new-folder', allowed: ipc.allowed, skipPermissions: args.target === 'server' };
      case 'project_subagent_add':
        return { id: 1, title: args.subagent.title };
      case 'project_subagent_report':
        return '/projects/20261231-x/subagents/1-1.md';
      case 'agent_start':
        return { cwd: args.cwd };
      case 'claude_sessions':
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
    isFocused: async () => true,
    onDragDropEvent: async () => () => {},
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
      setOptions: noop, setSession: noop, setValue: noop, focus: () => undefined, destroy: noop,
      renderer: { setScrollMargin: noop }, commands: { addCommand: noop },
    }),
  };
});
vi.mock('ace-builds/src-noconflict/mode-markdown', () => ({}));
vi.mock('ace-builds/src-noconflict/theme-monokai', () => ({}));
vi.mock('ace-builds/src-noconflict/keybinding-vscode', () => ({}));
vi.mock('ace-builds/src-noconflict/ext-language_tools', () => ({}));

let target: HTMLDivElement;
let page: Record<string, unknown> | undefined;

beforeEach(() => {
  target = document.createElement('div');
  document.body.append(target);
  HTMLElement.prototype.scrollTo = () => {};
  HTMLElement.prototype.scrollIntoView = () => {};
  globalThis.ResizeObserver = class {
    observe() {}
    unobserve() {}
    disconnect() {}
  } as unknown as typeof ResizeObserver;
  ipc.calls = [];
  ipc.allowed = true;
});

afterEach(async () => {
  if (page) await unmount(page);
  page = undefined;
  target.remove();
  ipc.listeners.clear();
  localStorage.clear();
});

const starts = () => ipc.calls.filter((c) => c.cmd === 'agent_start').map((c) => c.args);
const writes = (id: number) => ipc.calls.filter((c) => c.cmd === 'agent_write' && c.args.id === id).map((c) => JSON.parse(c.args.line));
const users = (id: number) => writes(id).filter((m) => m.type === 'user').map((m) => JSON.stringify(m));

function emit(name: string, payload: unknown) {
  for (const listener of ipc.listeners.get(name) ?? []) listener({ payload });
  flushSync();
}
const output = (id: number, message: unknown) => emit('agent_event', { id, line: JSON.stringify(message) });
const result = (text: string) => ({ type: 'result', subtype: 'success', num_turns: 1, duration_ms: 1, result: text });

const mainTab = { kind: 'chat', target: 'local', agent: 'claude', project: true, draftId: 'd-main' };
const subInfo = { id: 1, target: 'local', project: '20261231-x', parent: 'd-main', title: 'Fix it', cwd: '/repo', tree: '/repo', readOnly: false, running: true };

async function openPage(tabs: unknown[]) {
  ipc.state = JSON.stringify({ version: 1, active: 0, tabs });
  page = mount(Page, { target });
  await vi.waitFor(() => expect(starts()).toHaveLength(tabs.length));
  await vi.waitFor(() => expect(writes(1).length).toBeGreaterThan(0));
  output(1, { type: 'system', subtype: 'init', session_id: 's-main', model: 'm', tools: [] });
}

function callTool(name: string, args: unknown) {
  const message = { jsonrpc: '2.0', id: 5, method: 'tools/call', params: { name, arguments: args } };
  output(1, { type: 'control_request', request_id: `r-${name}`, request: { subtype: 'mcp_message', server_name: 'beckwell_projects', message } });
}

async function startSubagent() {
  await openPage([mainTab]);
  callTool('start_subagent', { project: '20261231-x', agent: 'claude', title: 'Fix it', prompt: 'Fix the bug', cwd: '/repo' });
  await vi.waitFor(() => expect(starts()).toHaveLength(2));
  await vi.waitFor(() => expect(writes(2).length).toBeGreaterThan(0));
  output(2, { type: 'system', subtype: 'init', session_id: 's-sub', model: 'm', tools: [] });
  await vi.waitFor(() => expect(users(2)).toHaveLength(1));
}

const frontTab = () => target.querySelector('[data-annotate="subagent-bar"]')?.closest<HTMLElement>('[style*="visibility"]')?.style.visibility;

describe('sub-agents through the page', () => {
  it('opens behind the main tab without the tools, and its answer goes back to the main session', async () => {
    await startSubagent();
    expect(starts()[1]).toMatchObject({ cwd: '/repo', agent: 'claude', project: null, readOnly: false });
    expect(users(2)[0]).toContain('Fix the bug');
    expect(frontTab()).toBe('visible');
    expect(target.querySelector('[data-annotate="subagent-bar"]')!.textContent).toContain('working');

    output(2, result('Fixed in a.ts'));

    await vi.waitFor(() => expect(users(1)).toHaveLength(1));
    expect(users(1)[0]).toContain('Fixed in a.ts');
    const report = ipc.calls.find((c) => c.cmd === 'project_subagent_report')!;
    expect(report.args).toMatchObject({ project: '20261231-x', id: 1, report: { outcome: 'finished', text: 'Fixed in a.ts', sessionId: 's-sub' } });
  });

  it('shows a card with the whole prompt, marks the tab, and starts after Allow', async () => {
    ipc.allowed = false;
    await openPage([mainTab, { kind: 'chat', target: 'local', agent: 'claude', draftId: 'd-other' }]);
    callTool('start_subagent', { project: '20261231-x', agent: 'claude', title: 'Fix it', prompt: 'Line 1\nLine\u202e 2', cwd: '/repo' });
    await vi.waitFor(() => (flushSync(), expect(target.querySelector('[data-annotate="subagent-approval"]')).not.toBeNull()));
    const card = target.querySelector('[data-annotate="subagent-approval"]')!;
    expect(card.querySelector('[data-annotate="approval-folder"]')!.textContent).toBe('/repo');
    // A character that reorders the text around it is shown as its code
    expect(card.querySelector('[data-annotate="approval-prompt"]')!.textContent).toBe('Line 1\nLine\\u{202e} 2');
    expect(target.querySelector('[data-tab-id]')!.textContent).toContain('!');
    expect(JSON.stringify(writes(1).at(-1))).toContain('waiting for the user');
    expect(starts()).toHaveLength(2);

    [...card.querySelectorAll('button')].find((b) => b.textContent === 'Allow')!.click();
    await vi.waitFor(() => expect(starts()).toHaveLength(3));
    flushSync();
    expect(ipc.calls.find((c) => c.cmd === 'project_folder_allow')!.args).toEqual({ session: 's-main', target: 'local', project: '20261231-x', cwd: '/repo', readOnly: false });
    expect(target.querySelector('[data-annotate="subagent-approval"]')).toBeNull();
    expect(target.querySelector('[data-tab-id]')!.textContent).not.toContain('!');
  });

  it('warns on the card about a target that skips permission prompts', async () => {
    ipc.allowed = false;
    await openPage([{ ...mainTab, target: 'server' }]);
    callTool('start_subagent', { project: '20261231-x', agent: 'claude', title: 'Fix it', prompt: 'x', cwd: '/repo' });
    await vi.waitFor(() => (flushSync(), expect(target.querySelector('[data-annotate="approval-unasked"]')?.textContent).toContain('server skips permission prompts')));
  });

  it('does not start the thread of a read-only Codex while an MCP server offers tools', async () => {
    const readOnly = { ...subInfo, readOnly: true, running: false };
    await openPage([mainTab, ...['d-1', 'd-2'].map((draftId) => ({ kind: 'chat', target: 'local', agent: 'codex', cwd: '/repo', draftId, subagent: readOnly }))]);
    for (const [id, tools] of [[2, { write: {} }], [3, {}]] as const) {
      expect(starts()[id - 1]).toMatchObject({ agent: 'codex', readOnly: true });
      await vi.waitFor(() => expect(writes(id)).toHaveLength(1));
      output(id, { id: writes(id)[0].id, result: {} });
      await vi.waitFor(() => expect(writes(id).at(-1).method).toBe('mcpServerStatus/list'));
      output(id, { id: writes(id).at(-1).id, result: { data: [{ name: 'files', tools }] } });
    }
    await vi.waitFor(() => expect(writes(3).at(-1).method).toBe('thread/start'));
    expect(writes(3).at(-1).params).toMatchObject({ sandbox: 'read-only', approvalPolicy: 'never' });
    expect(writes(2).some((m) => m.method === 'thread/start')).toBe(false);
    expect(target.textContent).toContain('MCP servers offer tools');
  });

  it('works on the target of the main tab, with its records and its --ask-permissions', async () => {
    await openPage([{ ...mainTab, target: 'server', askPermissions: true }]);
    expect(starts()[0]).toMatchObject({ target: 'server', cwd: '/projects', askPermissions: true, project: { toolServer: 'beckwell_projects' } });
    callTool('create_project', { topic: 'x', title: 'X' });
    callTool('start_subagent', { project: '20261231-x', agent: 'claude', title: 'Fix it', prompt: 'Fix the bug', cwd: '/repo' });
    await vi.waitFor(() => expect(starts()).toHaveLength(2));
    expect(starts()[1]).toMatchObject({ target: 'server', cwd: '/repo', askPermissions: true, project: null });
    await vi.waitFor(() => expect(writes(2).length).toBeGreaterThan(0));
    output(2, { type: 'system', subtype: 'init', session_id: 's-sub', model: 'm', tools: [] });
    await vi.waitFor(() => expect(users(2)).toHaveLength(1));
    output(2, result('Done'));
    await vi.waitFor(() => expect(users(1)).toHaveLength(1));
    const used = ipc.calls.filter((c) => c.cmd.startsWith('project'));
    expect(used.map((c) => c.cmd)).toContain('project_subagent_report');
    expect(used.filter((c) => c.args.target !== 'server')).toEqual([]);
  });

  it('opens a session handed over on the command line as an ordinary tab, as before', async () => {
    // beckwell --target server --resume s-9 --ask-permissions --title Review --summary Why /repo (what nodhatch runs)
    const request = { target: 'server', mode: 'chat', message: null, submit: false, cwd: '/repo', ask_permissions: true, from_top: false, title: 'Review', summary: 'Why' };
    ipc.cliRequests = [{ ...request, agent: 'claude', resume: 's-9' }, { ...request, agent: 'codex', resume: 't-9' }];
    // Written by a version without project tabs
    ipc.state = JSON.stringify({ version: 1, active: 0, tabs: [{ kind: 'chat', target: 'server', agent: 'claude', cwd: '/old', persistent: true, attach: 'p-1' }] });
    page = mount(Page, { target });
    await vi.waitFor(() => expect(starts()).toHaveLength(3));
    await vi.waitFor(() => expect(writes(3).length).toBeGreaterThan(0));
    output(3, { id: writes(3)[0].id, result: {} });
    await vi.waitFor(() => expect(writes(3).some((m) => m.method === 'thread/resume')).toBe(true));

    const plain = { target: 'server', project: null, readOnly: false };
    expect(starts()[0]).toMatchObject({ ...plain, agent: 'claude', cwd: '/old', resume: null, askPermissions: false, persistent: { id: 'p-1', attach: true } });
    expect(starts()[1]).toMatchObject({ ...plain, agent: 'claude', cwd: '/repo', resume: 's-9', askPermissions: true, persistent: null });
    expect(starts()[2]).toMatchObject({ ...plain, agent: 'codex', cwd: '/repo', resume: 't-9', askPermissions: true, persistent: null });
    expect(writes(3).find((m) => m.method === 'thread/resume').params).toEqual({ threadId: 't-9' });
    expect(writes(3)[0].params).not.toHaveProperty('capabilities');
    expect(ipc.calls.filter((c) => c.cmd.startsWith('project'))).toEqual([]);
    expect(target.querySelector('[data-annotate="project-badge"], [data-annotate="toggle-files"]')).toBeNull();
    expect(target.textContent).toContain('Review');
  });

  it('sends a report to the main session also after the user has stopped it', async () => {
    await startSubagent();
    // The main session gets a first report and is stopped while it answers
    output(2, result('First'));
    await vi.waitFor(() => expect(users(1)).toHaveLength(1));
    target.querySelector<HTMLButtonElement>('button[aria-label="Stop"]')!.click();
    await vi.waitFor(() => expect(JSON.stringify(writes(1).at(-1))).toContain('interrupt'));
    output(1, { type: 'result', subtype: 'error_during_execution', is_error: true });

    output(2, result('Second'));

    await vi.waitFor(() => expect(users(1)).toHaveLength(2));
    expect(users(1)[1]).toContain('Second');
  });

  it('tells the main session when the process of a sub-agent ends in the middle of a turn', async () => {
    await startSubagent();
    emit('agent_exit', { id: 2, code: 1 });
    await vi.waitFor(() => expect(users(1)).toHaveLength(1));
    expect(users(1)[0]).toContain('ended without completing its turn');
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(ipc.calls.filter((c) => c.cmd === 'project_subagent_report')).toHaveLength(1);
  });

  it('reopens the link after a restart and does not go on by itself', async () => {
    await openPage([mainTab, { kind: 'chat', target: 'local', agent: 'claude', cwd: '/repo', resume: 's-sub', draftId: 'd-sub', userTitle: 'Fix it', subagent: subInfo }]);
    await vi.waitFor(() => expect(target.querySelector('[data-annotate="message-queue"]')?.textContent).toContain('held'));
    expect(target.querySelector<HTMLTextAreaElement>('[data-annotate="message-queue"] textarea')!.value).toContain('was cut off');
    expect(target.querySelector('[data-annotate="subagent-bar"]')!.textContent).toContain('Fix it');
    expect(target.querySelector('[data-annotate="subagent-badge"]')).not.toBeNull();
    expect(users(1)).toEqual([]);
  });

  /** The tabs in the tab bar. Sub-agents that are dots have a * in front */
  const tabNames = () =>
    [...target.querySelectorAll('[data-tab-id]')].map((tab) => {
      const dot = tab.querySelector('[data-annotate="subagent-dot"]');
      return dot ? `*${dot.getAttribute('aria-label')!.replace(/^Sub-agent (.*), .*$/, '$1')}` : tab.querySelector('.truncate')?.textContent;
    });
  const other = { kind: 'chat', target: 'local', agent: 'claude', draftId: 'd-other', userTitle: 'Other' };
  const sub = { kind: 'chat', target: 'local', agent: 'claude', cwd: '/repo', draftId: 'd-sub', userTitle: 'Fix it', subagent: { ...subInfo, running: false } };
  const dot = () => target.querySelector<HTMLButtonElement>('[data-annotate="subagent-dot"]')!;

  it('opens as a dot right after the main tab, before the tabs that follow', async () => {
    await openPage([{ ...mainTab, userTitle: 'Main' }, other]);
    callTool('start_subagent', { project: '20261231-x', agent: 'claude', title: 'Fix it', prompt: 'Fix the bug', cwd: '/repo' });
    await vi.waitFor(() => expect(starts()).toHaveLength(3));

    expect(tabNames()).toEqual(['Main', '*Fix it', 'Other']);
  });

  it('shows in the dot what the sub-agent is doing', async () => {
    await startSubagent();
    expect(dot().getAttribute('aria-label')).toBe('Sub-agent Fix it, working');
    expect(dot().querySelector('.tab-working-indicator')).not.toBeNull();

    output(2, { type: 'control_request', request_id: 'p', request: { subtype: 'can_use_tool', tool_name: 'Bash', input: {} } });
    expect(dot().querySelector('.tab-answer-indicator')!.textContent).toBe('!');

    output(2, result('Done'));
    emit('agent_exit', { id: 2, code: 0 });
    expect(dot().getAttribute('aria-label')).toBe('Sub-agent Fix it, not running');
    expect(dot().querySelector('.tab-working-indicator, .tab-answer-indicator')).toBeNull();
  });

  it('leaves the dots out of the tab numbers, and brings one to the front with a click', async () => {
    await openPage([{ ...mainTab, userTitle: 'Main' }, sub, other]);
    const painted = () => [...target.querySelectorAll<HTMLElement>('[data-tab-id]')].flatMap((tab, index) => (tab.style.backgroundColor ? [index] : []));
    await vi.waitFor(() => expect(target.querySelector('[data-tab-id="3"]')!.textContent!.trim()).toMatch(/^2/));

    window.dispatchEvent(new KeyboardEvent('keydown', { key: '2', ctrlKey: true, bubbles: true }));
    flushSync();
    expect(painted()).toEqual([2]);
    expect(dot().getAttribute('aria-current')).toBeNull();

    dot().click();
    flushSync();
    // The main tab and its dot look like one tab
    expect(painted()).toEqual([0, 1]);
    expect(dot().getAttribute('aria-current')).toBe('true');
  });

  it('reopens scattered sub-agents after their main tab, and shows one as an ordinary tab once the main tab is closed', async () => {
    await openPage([{ ...mainTab, userTitle: 'Main' }, other, sub]);
    expect(tabNames()).toEqual(['Main', '*Fix it', 'Other']);

    target.querySelector<HTMLElement>('[data-tab-id] [aria-label="Close tab"]')!.click();
    flushSync();
    expect(tabNames()).toEqual(['Fix it', 'Other']);
  });
});
