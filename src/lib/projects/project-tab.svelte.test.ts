// @vitest-environment jsdom
import { flushSync, mount, unmount } from 'svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import ChatTab from '../ChatTab.svelte';
import { PROJECT_INSTRUCTIONS } from './instructions';

// From the start of a project tab to a tool call of the agent and back, with Tauri's IPC and ACE mocked

const ipc = vi.hoisted(() => ({
  listeners: new Map<string, Set<(event: { payload: unknown }) => void>>(),
  calls: [] as { cmd: string; args: any }[],
  prepareError: null as string | null,
  sessions: '',
  projects: [] as unknown[],
}));

vi.mock('@tauri-apps/api/core', () => ({
  async invoke(cmd: string, args?: any) {
    ipc.calls.push({ cmd, args });
    if (cmd === 'projects_prepare') {
      if (ipc.prepareError) throw ipc.prepareError;
      return '/projects';
    }
    if (cmd === 'agent_start') return { cwd: args.cwd };
    if (cmd === 'project_create') return { project: '20261231-x', path: '/projects/20261231-x', title: 'X' };
    if (cmd === 'claude_sessions') return ipc.sessions;
    if (cmd === 'project_list') return ipc.projects;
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
let component: Record<string, unknown> | undefined;
let processId = 0;

beforeEach(() => {
  target = document.createElement('div');
  document.body.append(target);
  HTMLElement.prototype.scrollTo = () => {};
  processId = 0;
  ipc.calls = [];
  ipc.prepareError = null;
  ipc.sessions = '';
  ipc.projects = [];
});

afterEach(async () => {
  if (component) await unmount(component);
  component = undefined;
  target.remove();
  ipc.listeners.clear();
});

const of = (cmd: string) => ipc.calls.filter((call) => call.cmd === cmd).map((call) => call.args);
const written = () => of('agent_write').map((args) => JSON.parse(args.line));

function open(props: Record<string, unknown>) {
  component = mount(ChatTab, {
    target,
    props: { target: 'local', active: true, agent: 'claude', generation: 1, allocateProcessId: () => ++processId, onTitleChange: () => {}, ...props } as never,
  });
}

function output(message: unknown) {
  for (const listener of ipc.listeners.get('agent_event') ?? []) listener({ payload: { id: processId, line: JSON.stringify(message) } });
  flushSync();
}

describe('a project tab', () => {
  it('starts Claude in the projects root with the tools and records the calling session', async () => {
    open({ project: true, initialCwd: '/elsewhere' });
    await vi.waitFor(() => expect(of('agent_start')).toHaveLength(1));
    expect(of('agent_start')[0]).toMatchObject({ cwd: '/projects', project: { instructions: PROJECT_INSTRUCTIONS, toolServer: 'beckwell_projects' } });
    await vi.waitFor(() => expect(written().length).toBeGreaterThan(0));

    output({ type: 'system', subtype: 'init', session_id: 's-1', model: 'm', tools: [] });
    output({
      type: 'control_request',
      request_id: 'r-1',
      request: {
        subtype: 'mcp_message',
        server_name: 'beckwell_projects',
        message: { jsonrpc: '2.0', id: 5, method: 'tools/call', params: { name: 'create_project', arguments: { topic: 'x', title: 'X' } } },
      },
    });

    await vi.waitFor(() => expect(written().some((m) => m.response?.request_id === 'r-1')).toBe(true));
    expect(of('project_create')[0]).toMatchObject({ topic: 'x', title: 'X', session: { agent: 'claude', sessionId: 's-1' } });
    expect(JSON.stringify(written().at(-1))).toContain('20261231-x');
    expect(target.querySelector('[data-annotate="project-badge"]')).not.toBeNull();
    // The session belongs to the records on this machine
    expect(target.querySelector('[data-annotate="move-session"]')).toBeNull();
  });

  it('gives Codex the instructions and the tools when the thread starts', async () => {
    open({ project: true, agent: 'codex' });
    await vi.waitFor(() => expect(written()).toHaveLength(1));
    output({ id: written()[0].id, result: {} });
    await vi.waitFor(() => expect(written().some((m) => m.method === 'thread/start')).toBe(true));

    const start = written().find((m) => m.method === 'thread/start');
    expect(start.params.developerInstructions).toBe(PROJECT_INSTRUCTIONS);
    expect(start.params.dynamicTools[0].name).toBe('beckwell_projects');
  });

  it('does not start the agent when the projects root cannot be made', async () => {
    ipc.prepareError = 'Failed to create /projects';
    open({ project: true });
    await vi.waitFor(() => expect(target.textContent).toContain('Failed to create /projects'));
    expect(of('agent_start')).toEqual([]);
  });

  it('lists the projects with who worked on them, and goes on with one of them', async () => {
    ipc.projects = [
      { project: 'p-1', title: 'Mine', status: 'active', updatedAt: '2026-03-01T00:00:00Z', sessions: [{ agent: 'claude', sessionId: 's-old' }] },
      { project: 'p-2', title: 'Theirs', status: 'active', updatedAt: '2026-02-01T00:00:00Z', sessions: [{ agent: 'codex', sessionId: 't-old' }] },
    ];
    const onOpenSession = vi.fn(async (..._: unknown[]) => 'Codex is not available here');
    open({ project: true, onOpenSession });
    await vi.waitFor(() => expect(written().length).toBeGreaterThan(0));
    output({ type: 'control_response', response: { subtype: 'success', request_id: 'initialize', response: {} } });
    await vi.waitFor(() => (flushSync(), expect(target.querySelectorAll('[data-row]')).toHaveLength(2)));

    const rows = [...target.querySelectorAll('[data-row]')];
    expect(rows.map((row) => row.textContent)).toEqual([expect.stringMatching(/Mine.*Claude/s), expect.stringMatching(/Theirs.*Codex/s)]);
    // Another agent's session needs a tab of that agent
    rows[1].querySelector('button')!.click();
    expect(onOpenSession).toHaveBeenCalledWith(expect.objectContaining({ agent: 'codex', sessionId: 't-old' }), expect.any(Function));
    // Refused: this tab stays, and tells why
    await vi.waitFor(() => (flushSync(), expect(target.textContent).toContain('Codex is not available here')));
    expect(of('agent_start')).toHaveLength(1);
    rows[0].querySelector('button')!.click();
    await vi.waitFor(() => expect(of('agent_start')).toHaveLength(2));
    expect(of('agent_start')[1]).toMatchObject({ resume: 's-old' });
  });

  it('adds nothing to an ordinary tab', async () => {
    open({ initialCwd: '/repo' });
    await vi.waitFor(() => expect(of('agent_start')).toHaveLength(1));
    expect(of('agent_start')[0]).toMatchObject({ cwd: '/repo', project: null });
    expect(of('projects_prepare')).toEqual([]);
  });
});
