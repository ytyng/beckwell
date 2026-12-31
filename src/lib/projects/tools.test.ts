import { describe, expect, it } from 'vitest';
import { createProjectTools, localIsoTime, type SessionRef } from './tools';

const NOW = new Date(2026, 11, 31, 9, 5, 7);

function setup(session: SessionRef | null = { agent: 'codex', sessionId: 's-1' }) {
  const calls: { command: string; args: Record<string, unknown> }[] = [];
  const tools = createProjectTools({
    invoke: async (command, args) => {
      calls.push({ command, args });
      return { project: '20261231-x' };
    },
    session: () => session,
    now: () => NOW,
  });
  return { tools, calls };
}

describe('localIsoTime', () => {
  it('writes the local date and time with the offset', () => {
    const text = localIsoTime(NOW);
    expect(text).toMatch(/^2026-12-31T09:05:07[+-]\d{2}:\d{2}$/);
    expect(new Date(text).getTime()).toBe(NOW.getTime());
  });
});

describe('createProjectTools', () => {
  it('records the session that called the tool, not one named by the model', async () => {
    const { tools, calls } = setup();
    const result = await tools.call('create_project', { topic: 'x', title: 'X', session: { agent: 'claude', sessionId: 'fake' } });
    expect(calls).toEqual([
      { command: 'project_create', args: { topic: 'x', title: 'X', session: { agent: 'codex', sessionId: 's-1' }, now: localIsoTime(NOW) } },
    ]);
    expect(result.content).toEqual([{ type: 'text', text: JSON.stringify({ project: '20261231-x' }, null, 2) }]);
  });

  it('passes the summary with its status and never replaces edits by default', async () => {
    const { tools, calls } = setup(null);
    await tools.call('update_summary', { project: 'p', summary: 'done', status: 'done' });
    await tools.call('update_summary', { project: 'p', summary: 'again', replace_edited: true });
    expect(calls.map((c) => c.args.update)).toEqual([
      { summary: 'done', status: 'done', replaceEdited: false },
      { summary: 'again', status: null, replaceEdited: true },
    ]);
    expect(calls[0].args.session).toBeNull();
  });

  it('tells which project a successful call was about', async () => {
    const named: string[] = [];
    const tools = createProjectTools({ invoke: async (command) => { if (command === 'project_update_summary') throw new Error('no'); return { project: 'created' }; }, session: () => null, onProject: (name) => named.push(name) });
    await tools.call('create_project', { topic: 'x', title: 'X' });
    await tools.call('search_projects', { query: '' });
    await expect(tools.call('update_summary', { project: 'p', summary: 's' })).rejects.toThrow('no');
    expect(named).toEqual(['created']);
  });

  it('refuses missing or wrongly typed arguments without calling the app', async () => {
    const { tools, calls } = setup();
    await expect(tools.call('create_project', { topic: 'x' })).rejects.toThrow('title must be a string');
    await expect(tools.call('search_projects', { query: 3 })).rejects.toThrow('query must be a string');
    await expect(tools.call('update_summary', { project: 'p', summary: 's', status: 1 })).rejects.toThrow('status must be a string');
    await expect(tools.call('nothing', {})).rejects.toThrow('Unknown tool');
    expect(calls).toEqual([]);
  });

  it('hands sub-agent calls over only where sub-agents exist', async () => {
    const { tools } = setup();
    await expect(tools.call('start_subagent', {})).rejects.toThrow('Unknown tool');
    const started: unknown[] = [];
    const done = async (...args: unknown[]) => void started.push(args);
    const withSubagents = createProjectTools({ invoke: async () => null, session: () => null, subagents: { start: done, send: done, read: done, list: done, stop: done } });
    await withSubagents.call('start_subagent', { project: 'p', agent: 'codex', title: 't', prompt: 'x' });
    expect(started).toEqual([[{ project: 'p', agent: 'codex', title: 't', prompt: 'x', cwd: null, readOnly: false }]]);
    await expect(withSubagents.call('start_subagent', { project: 'p', agent: 'shell', title: 't', prompt: 'x' })).rejects.toThrow('agent must be one of');
    expect(withSubagents.tools.length).toBeGreaterThan(tools.tools.length);
  });

  it('describes every tool it can run', async () => {
    const { tools } = setup();
    for (const tool of tools.tools) {
      const args = Object.fromEntries((tool.inputSchema.required as string[]).map((name) => [name, 'x']));
      await expect(tools.call(tool.name, args)).resolves.toBeDefined();
    }
  });
});
