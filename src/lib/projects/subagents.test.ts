import { describe, expect, it } from 'vitest';
import { firstPrompt, reportMessage, SubagentManager, type PendingApproval, type StartRequest, type SubagentInfo, type SubagentTab, type TurnEnd, type UnsavedReport, parseUnsaved } from './subagents';

const PROJECT = '20261231-x';
const MAIN = 'draft-main';

function setup(max = 4) {
  const tabs: SubagentTab[] = [];
  const calls: string[] = [];
  const told: { text: string; hold: boolean }[] = [];
  const sent: { tabId: number; text: string }[] = [];
  const approvals: PendingApproval[] = [];
  const allowed = new Set<string>();
  const reports: any[] = [];
  const kept: UnsavedReport[][] = [];
  const state = { skip: false, asks: false, session: 's-1' as string | null, confirm: 'never' as 'never' | 'always' | 'new-folder', movedTo: null as string | null, held: false, turnGoing: true, mainOpen: true, saveError: null as string | null };
  const manager = new SubagentManager({
    async invoke(command, args: any) {
      calls.push(command);
      if (command === 'project_workplace') return { cwd: state.movedTo ?? args.cwd ?? `/p/${PROJECT}`, confirm: state.confirm, skipPermissions: state.skip, allowed: [args.readOnly, false].some((readOnly) => allowed.has(`${args.session} ${args.project} ${args.cwd} ${readOnly}`)), tree: args.cwd?.split('/src')[0] ?? `/p/${PROJECT}`, maxSubagents: max };
      if (command === 'project_subagent_report') reports.push(args);
      if (command === 'project_folder_allow') allowed.add(`${args.session} ${args.project} ${args.cwd} ${args.readOnly}`);
      if (command === 'project_subagent_add') return { id: tabs.length + 1, title: args.subagent.title };
      if (command === 'project_subagent_report') {
        if (state.saveError) throw state.saveError;
        return `/p/${PROJECT}/subagents/${args.id}-1.md`;
      }
      if (command === 'project_subagent_read') return { report: 'saved' };
      if (command === 'project_subagent_list') return [1, 2].map((id) => ({ id, agent: 'codex', title: `t${id}`, cwd: '/r', readOnly: false, outcome: null }));
    },
    tabs: () => tabs,
    open: (agent, info, prompt) => {
      tabs.push({ tabId: 10 + info.id, agent, info, state: undefined });
      sent.push({ tabId: 10 + info.id, text: prompt });
    },
    chat: (tabId) => ({
      enqueue: (text) => (sent.push({ tabId, text }), state.held ? 'held' : 'queued'),
      stopTurn: async () => state.turnGoing,
      recentText: () => 'recent',
    }),
    mainChat: (parent) =>
      state.mainOpen && parent === MAIN
        ? { enqueue: (text, options) => (told.push({ text, hold: options?.hold ?? false }), 'queued'), stopTurn: async () => false, recentText: () => '' }
        : undefined,
    showApprovals: (next) => approvals.splice(0, approvals.length, ...next),
    mainSession: () => state.session,
    asksPermissions: () => state.asks,
    keepUnsaved: (list) => kept.push(list),
    now: () => new Date(2026, 11, 31),
  });
  return { manager, tools: manager.toolsFor(MAIN, 'local'), tabs, calls, told, sent, state, approvals, allowed, reports, kept };
}

const request = (extra: Partial<StartRequest> = {}): StartRequest => ({ project: PROJECT, agent: 'codex', title: 'Fix', prompt: 'Do it', cwd: '/repo', readOnly: false, ...extra });
const turn = (extra: Partial<TurnEnd> = {}): TurnEnd => ({ outcome: 'finished', text: 'All done', sessionId: 't-1', backgroundTasks: 0, ...extra });

describe('starting a sub-agent', () => {
  it('returns at once with a name and gives the task to a new tab', async () => {
    const { tools, tabs, sent } = setup();
    expect(await tools.start(request())).toMatchObject({ subagent: `${PROJECT}/1`, cwd: '/repo' });
    expect(tabs[0].info).toMatchObject({ parent: MAIN, tree: '/repo', running: true });
    expect(sent[0].text).toContain('Do it');
    expect(sent[0].text).toContain(`/p/${PROJECT}`);
  });

  it('refuses a second one changing the same working tree, also when both are asked for at once', async () => {
    const { tools, tabs } = setup();
    const results = await Promise.allSettled([tools.start(request()), tools.start(request({ cwd: '/repo/src' }))]);
    expect(results.map((r) => r.status)).toEqual(['fulfilled', 'rejected']);
    expect(String((results[1] as PromiseRejectedResult).reason)).toContain('separate git worktree');
    expect(tabs).toHaveLength(1);

    await tools.start(request({ readOnly: true }));
    await tools.start(request({ cwd: '/repo-worktree' }));
    expect(tabs).toHaveLength(3);
  });

  it('allows the same tree again once the first one has ended its turn', async () => {
    const { manager, tools, tabs } = setup();
    await tools.start(request());
    await manager.turnEnded(11, turn());
    await tools.start(request());
    expect(tabs).toHaveLength(2);
  });

  it('refuses a read-only OpenCode, which nothing would hold to it', async () => {
    const { tools, calls } = setup();
    await expect(tools.start(request({ agent: 'opencode', readOnly: true }))).rejects.toThrow('cannot be started read-only');
    expect(calls).toEqual([]);
  });

  it('keeps targets apart: the same names, folders and limits on another one are not the same', async () => {
    const { manager, tools, tabs } = setup(1);
    await tools.start(request());
    const remote = manager.toolsFor('draft-remote', 'server');
    await remote.start(request());
    expect(tabs.map((t) => t.info.target)).toEqual(['local', 'server']);
    // Its number is 2 in this setup; number 1 belongs to the local project
    await expect(remote.send(`${PROJECT}/1`, 'x')).rejects.toThrow('closed');
    await expect(remote.send(`${PROJECT}/2`, 'x')).resolves.toBeDefined();
  });

  it('stops at the limit, and counts one waiting for the user', async () => {
    const { manager, tools, tabs } = setup(1);
    await tools.start(request());
    await manager.turnEnded(11, turn());
    tabs[0].state = 'needs-answer';
    await expect(tools.start(request({ cwd: '/other' }))).rejects.toThrow('the limit is 1');
    tabs[0].state = 'needs-prompt';
    await expect(tools.start(request({ cwd: '/other' }))).resolves.toBeDefined();
  });
});

describe('asking the user first', () => {
  it('tells the agent it is waiting, and starts only after the user allows it', async () => {
    const { manager, tools, tabs, approvals, state, told } = setup();
    state.confirm = 'new-folder';
    expect(await tools.start(request())).toMatchObject({ state: 'waiting for the user', cwd: '/repo' });
    expect(tabs).toEqual([]);
    expect(approvals).toEqual([expect.objectContaining({ parent: MAIN, action: 'start', agent: 'codex', cwd: '/repo', prompt: 'Do it', readOnly: false, remember: true })]);
    expect(await tools.list(PROJECT)).toContainEqual(expect.objectContaining({ subagent: null, state: 'waiting for the user to allow it' }));

    await manager.answer(approvals[0].id, true);
    expect(tabs).toHaveLength(1);
    expect(approvals).toEqual([]);
    expect(told).toEqual([]);
  });

  it('remembers the folder, but not for a folder inside it or for more rights', async () => {
    const { manager, tools, tabs, approvals, state } = setup();
    state.confirm = 'new-folder';
    await tools.start(request({ readOnly: true }));
    await manager.answer(approvals[0].id, true);
    await tools.start(request({ readOnly: true }));
    expect(tabs).toHaveLength(2);

    await tools.start(request({ readOnly: true, cwd: '/repo/src' }));
    await tools.start(request());
    expect(tabs).toHaveLength(2);
    expect(approvals.map((a) => [a.cwd, a.readOnly])).toEqual([['/repo/src', true], ['/repo', false]]);
  });

  it('starts nothing when the user refuses, and tells the main session once', async () => {
    const { manager, tools, tabs, approvals, state, told, allowed } = setup();
    state.confirm = 'new-folder';
    await tools.start(request());
    const { id } = approvals[0];
    await manager.answer(id, false);
    await manager.answer(id, true);
    expect(tabs).toEqual([]);
    expect(allowed.size).toBe(0);
    expect(told.map((t) => t.text)).toEqual([expect.stringContaining('refused by the user')]);
  });

  it('does not let another session use what was allowed for a project by naming it', async () => {
    const { manager, tools, tabs, approvals, state } = setup();
    state.confirm = 'new-folder';
    await tools.start(request({ readOnly: true }));
    await manager.answer(approvals[0].id, true);
    await manager.turnEnded(11, turn());
    expect(tabs).toHaveLength(1);

    state.session = 's-2';
    await tools.start(request({ readOnly: true }));
    expect(tabs).toHaveLength(1);
    expect(approvals.map((a) => a.session)).toEqual(['s-2']);
    // Nor through the sub-agent the first one started
    expect(await tools.send(`${PROJECT}/1`, 'More')).toMatchObject({ state: 'waiting for the user' });

    // The first session, resumed, is not asked again, but it is for another project
    state.session = 's-1';
    await tools.start(request({ readOnly: true }));
    expect(tabs).toHaveLength(2);
    await tools.start(request({ readOnly: true, project: '20261230-other' }));
    expect(tabs).toHaveLength(2);
    expect(approvals.at(-1)).toMatchObject({ session: 's-1', project: '20261230-other' });
  });

  it('does not give the answer to another session opened in the tab meanwhile', async () => {
    const { manager, tools, tabs, approvals, state, told, allowed } = setup();
    state.confirm = 'new-folder';
    await tools.start(request());
    state.session = 's-2';
    await manager.answer(approvals[0].id, true);
    expect(tabs).toEqual([]);
    expect(allowed.size).toBe(0);
    expect(told[0].text).toContain('another session');
  });

  it('says on the card when nothing will be asked any more', async () => {
    const { tools, approvals, state } = setup();
    state.confirm = 'new-folder';
    state.skip = true;
    await tools.start(request());
    await tools.start(request({ readOnly: true }));
    await tools.start(request({ agent: 'opencode' }));
    state.asks = true;
    await tools.start(request({ prompt: 'From a tab that asks' }));
    expect(approvals.map((a) => a.unasked)).toEqual([true, false, false, false]);
  });

  it('drops the request when the main tab closes', async () => {
    const { manager, tools, tabs, approvals, state } = setup();
    state.confirm = 'new-folder';
    await tools.start(request());
    const { id } = approvals[0];
    manager.mainClosed('another');
    expect(approvals).toHaveLength(1);
    manager.mainClosed(MAIN);
    expect(approvals).toEqual([]);
    await manager.answer(id, true);
    expect(tabs).toEqual([]);
  });

  it('does not use the answer for a folder that has become another one', async () => {
    const { manager, tools, tabs, approvals, state, told, allowed } = setup();
    state.confirm = 'new-folder';
    await tools.start(request());
    state.movedTo = '/elsewhere';
    await manager.answer(approvals[0].id, true);
    expect(tabs).toEqual([]);
    expect(allowed.size).toBe(0);
    expect(told[0].text).toContain('different folder');
  });

  it('asks every time with "always", remembers nothing on disk, and does not ask twice for the same request', async () => {
    const { manager, tools, tabs, approvals, state, allowed } = setup();
    state.confirm = 'always';
    await tools.start(request({ readOnly: true }));
    await expect(tools.start(request({ readOnly: true }))).rejects.toThrow('already been asked');
    expect(approvals[0].remember).toBe(false);
    await manager.answer(approvals[0].id, true);
    await tools.start(request({ readOnly: true }));
    expect(tabs).toHaveLength(1);
    expect(approvals).toHaveLength(1);
    expect(allowed.size).toBe(0);
    // The one the user allowed can be written to
    expect(await tools.send(`${PROJECT}/1`, 'More')).not.toHaveProperty('state');
  });

  it('asks about a read-only Claude as one that can change files, since its shell commands can', async () => {
    const { manager, tools, approvals, state, allowed } = setup();
    state.confirm = 'new-folder';
    await tools.start(request({ agent: 'claude', readOnly: true }));
    expect(approvals[0]).toMatchObject({ readOnly: true, enforced: false });
    await manager.answer(approvals[0].id, true);
    expect([...allowed]).toEqual([`s-1 ${PROJECT} /repo false`]);
  });

  it('checks the limits again when the answer comes', async () => {
    const { manager, tools, tabs, approvals, state, told } = setup();
    state.confirm = 'new-folder';
    await tools.start(request());
    await tools.start(request({ prompt: 'Something else' }));
    await manager.answer(approvals[0].id, true);
    await manager.answer(approvals[0].id, true);
    expect(tabs).toHaveLength(1);
    expect(told[0].text).toContain('already changing files');
  });

  it('asks before an instruction to one reopened from an earlier run whose folder was never allowed', async () => {
    const { manager, tools, tabs, approvals, state, sent } = setup();
    tabs.push({ tabId: 11, agent: 'codex', state: 'needs-prompt', info: { id: 1, target: 'local', project: PROJECT, parent: MAIN, title: 'Fix', cwd: '/repo', tree: '/repo', readOnly: false, running: false } });
    state.confirm = 'new-folder';
    expect(await tools.send(`${PROJECT}/1`, 'More')).toMatchObject({ state: 'waiting for the user' });
    expect(sent).toEqual([]);
    expect(approvals[0]).toMatchObject({ action: 'send', prompt: 'More', cwd: '/repo' });
    await manager.answer(approvals[0].id, true);
    expect(sent.at(-1)!.text).toContain('More');
    expect(tabs[0].info.running).toBe(true);
  });
});

describe('the end of a turn', () => {
  it('saves the answer before telling the main session', async () => {
    const { manager, tools, calls, told, tabs } = setup();
    await tools.start(request());
    await manager.turnEnded(11, turn({ backgroundTasks: 2 }));
    expect(calls.at(-1)).toBe('project_subagent_report');
    expect(told).toHaveLength(1);
    expect(told[0].text).toContain('All done');
    expect(told[0].text).toContain('2 background task(s)');
    expect(told[0].text).toContain('subagents/1-1.md');
    expect(tabs[0].info.running).toBe(false);
  });

  it('keeps the answer when the main tab is closed, and tells it when saving fails', async () => {
    const { manager, tools, calls, told, state } = setup();
    await tools.start(request());
    state.mainOpen = false;
    await manager.turnEnded(11, turn());
    expect(calls).toContain('project_subagent_report');
    expect(told).toEqual([]);

    state.mainOpen = true;
    state.saveError = 'disk full';
    manager.turnStarted(11);
    await manager.turnEnded(11, turn());
    expect(told[0].text).toContain('disk full');
    expect(told[0].text).toContain('All done');
  });

  it('keeps a report that could not be saved and saves it later, in order and once', async () => {
    const { manager, tools, told, state, reports, kept } = setup();
    await tools.start(request());
    state.saveError = 'ssh: connect refused';
    await manager.turnEnded(11, turn({ text: 'one' }));
    await manager.turnEnded(11, turn({ text: 'two' }));
    expect(told.map((t) => t.text)).toEqual([expect.stringContaining('not saved in the project folder yet'), expect.stringContaining('not saved')]);
    expect(kept.at(-1)!.map((r) => r.report.text)).toEqual(['one', 'two']);

    state.saveError = null;
    reports.length = 0;
    await Promise.all([manager.retryUnsaved(), manager.retryUnsaved()]);
    expect(reports.map((r) => r.report.text)).toEqual(['one', 'two']);
    expect(new Set(reports.map((r) => r.report.key)).size).toBe(2);
    expect(kept.at(-1)).toEqual([]);
    await manager.retryUnsaved();
    expect(reports).toHaveLength(2);
  });

  it('takes over the reports of the last run, and drops one whose project is gone', async () => {
    const { manager, tools, state, kept } = setup();
    await tools.start(request());
    state.saveError = 'offline';
    await manager.turnEnded(11, turn());
    const text = JSON.stringify(kept.at(-1));

    const next = setup();
    next.manager.restoreUnsaved(parseUnsaved(text));
    next.state.saveError = 'Unknown project: x';
    await next.manager.retryUnsaved();
    expect(next.reports).toHaveLength(1);
    expect(next.kept.at(-1)).toEqual([]);
    expect(parseUnsaved('{')).toEqual([]);
    expect(parseUnsaved('[1, {"target": "a"}]')).toEqual([]);
  });

  it('tells the end of the process once, and a turn the agent began by itself', async () => {
    const { manager, tools, told } = setup();
    await tools.start(request());
    await manager.turnEnded(11, turn({ outcome: 'failed' }));
    await manager.turnEnded(11, turn({ outcome: 'failed' }));
    expect(told).toHaveLength(1);
    await manager.turnEnded(11, turn({ text: 'background done' }));
    expect(told).toHaveLength(2);
  });

  it('tells a stop by the user but not one the main session asked for', async () => {
    const { manager, tools, told, calls } = setup();
    await tools.start(request());
    await manager.turnEnded(11, turn({ outcome: 'stopped' }));
    expect(told[0].text).toContain('stopped by the user');

    manager.turnStarted(11);
    await tools.stop(`${PROJECT}/1`);
    await manager.turnEnded(11, turn({ outcome: 'stopped' }));
    expect(told).toHaveLength(1);
    expect(calls.filter((c) => c === 'project_subagent_report')).toHaveLength(2);
  });

  it('frees one that is stopped before its turn began', async () => {
    const { tools, tabs, state } = setup();
    await tools.start(request());
    state.turnGoing = false;
    await tools.stop(`${PROJECT}/1`);
    expect(tabs[0].info.running).toBe(false);
  });

  it('tells when the user closes a working tab, not an idle one', async () => {
    const { manager, tools, told } = setup();
    await tools.start(request());
    await manager.tabClosed(11);
    await manager.tabClosed(11);
    expect(told).toHaveLength(1);
    expect(told[0].text).toContain('closed the tab');
  });
});

describe('sending, reading and listing', () => {
  it('sends to the same conversation and says when the user has stopped it', async () => {
    const { manager, tools, sent, tabs, state } = setup();
    await tools.start(request());
    await manager.turnEnded(11, turn());
    await tools.send(`${PROJECT}/1`, 'More');
    expect(sent.at(-1)).toMatchObject({ tabId: 11, text: expect.stringContaining('More') });
    expect(tabs[0].info.running).toBe(true);

    await manager.turnEnded(11, turn());
    state.held = true;
    expect(JSON.stringify(await tools.send(`${PROJECT}/1`, 'Again'))).toContain('The user stopped');
    expect(tabs[0].info.running).toBe(false);
  });

  it('checks the working tree again before an idle one goes on', async () => {
    const { manager, tools } = setup();
    await tools.start(request());
    await manager.turnEnded(11, turn());
    await tools.start(request());
    await expect(tools.send(`${PROJECT}/1`, 'More')).rejects.toThrow('already changing files');
    // One that is working takes the message into its queue
    await expect(tools.send(`${PROJECT}/2`, 'More')).resolves.toBeDefined();
  });

  it('refuses names it does not know and closed tabs', async () => {
    const { tools } = setup();
    await expect(tools.send('nothing', 'x')).rejects.toThrow('Unknown sub-agent');
    await expect(tools.send(`${PROJECT}/9`, 'x')).rejects.toThrow('closed');
  });

  it('shows the live state next to what is on disk', async () => {
    const { tools, tabs } = setup();
    await tools.start(request());
    expect(await tools.read(`${PROJECT}/1`)).toMatchObject({ state: 'working', report: 'saved', recentConversation: 'recent' });
    tabs[0].state = 'needs-answer';
    expect(await tools.list(PROJECT)).toMatchObject([{ subagent: `${PROJECT}/1`, state: expect.stringContaining('waiting for the user') }, { state: 'closed' }]);
  });
});

describe('after a restart of the app', () => {
  it('tells the main session, held, about the ones that were cut off', async () => {
    const { manager, tools, tabs, told } = setup();
    await tools.start(request());
    await tools.start(request({ cwd: '/other' }));
    tabs[1].info.running = false;
    manager.tellInterrupted();
    expect(told).toEqual([{ text: expect.stringContaining(`${PROJECT}/1`), hold: true }]);
    expect(tabs[0].info.running).toBe(false);
  });
});

describe('texts', () => {
  const info: SubagentInfo = { id: 1, target: 'local', project: PROJECT, parent: MAIN, title: 'Fix', cwd: '/r', tree: '/r', readOnly: true, running: true };

  it('cuts a long answer and points to the file', () => {
    const text = reportMessage(info, turn({ text: 'a'.repeat(10_000) }), { path: '/f.md' });
    expect(text.length).toBeLessThan(5_000);
    expect(text).toContain('cut here');
    expect(text).toContain('/f.md');
  });

  it('tells a read-only one not to change files', () => {
    expect(firstPrompt(info, '/p', 'x')).toContain('read-only');
    expect(firstPrompt({ ...info, readOnly: false }, '/p', 'x')).not.toContain('read-only');
  });
});
