import { describe, expect, it, vi } from 'vitest';
import { needsTargetConfig, parseSavedState, restorableTabs, SaveScheduler, serializeState, TAB_STATE_VERSION, type SavedState } from './tab-state';
import type { TargetInfo } from './tab-spec';

const targets: TargetInfo[] = [
  { name: 'local', kind: 'local', agents: ['claude', 'codex'], skipPermissions: false },
  { name: 'amedeo', kind: 'ssh', agents: ['claude', 'codex', 'opencode'], skipPermissions: true },
  { name: 'york', kind: 'kubernetes', agents: ['claude'], skipPermissions: true },
];

describe('parseSavedState', () => {
  it('round-trips a state through serializeState', () => {
    // Arrange
    const state: SavedState = {
      version: TAB_STATE_VERSION,
      active: 1,
      tabs: [
        { kind: 'launcher' },
        { kind: 'chat', target: 'amedeo', agent: 'claude', cwd: '~/workspace', resume: 'abc', persistent: true, askPermissions: true, attach: 'p-1', model: 'opus', draft: 'hi', draftId: 'd-1', autoTitle: 'Fix', userTitle: 'Mine', summary: 'Fixing', userSummary: 'Given', side: { cwd: '/tmp' }, panes: { terminal: false, files: true } },
        { kind: 'terminal', target: 'local', agent: 'shell', cwd: '/Users/me', draft: 'ls', autoTitle: 'Build', userTitle: 'Builds', summary: 'Building', userSummary: 'Given too', side: { cwd: null }, panes: { terminal: true } },
        { kind: 'chat', target: 'amedeo', agent: 'opencode', resume: 'ses_1', model: 'openai/gpt-5' },
        { kind: 'chat', target: 'local', agent: 'codex', resume: 't-1', project: true },
        { kind: 'chat', target: 'local', agent: 'codex', draftId: 'd-2', subagent: { id: 1, target: 'local', project: '20261231-x', parent: 'd-1', title: 'Fix', cwd: '/r', tree: '/r', readOnly: false, running: true } },
      ],
    };

    // Act
    const parsed = parseSavedState(serializeState(state));

    // Assert
    expect(parsed).toEqual(state);
  });

  it('drops chat tabs of the removed pi agent and reopens its terminal tabs as a shell', () => {
    // Arrange: a tabs.json written by a version before pi was removed
    const text = JSON.stringify({
      version: TAB_STATE_VERSION,
      active: 2,
      tabs: [
        { kind: 'chat', target: 'local', agent: 'pi', resume: '01a23b69-9983' },
        { kind: 'terminal', target: 'amedeo', agent: 'pi', draft: 'unsent' },
        { kind: 'chat', target: 'local', agent: 'claude' },
      ],
    });

    // Act
    const parsed = parseSavedState(text);

    // Assert: the terminal tab's draft is kept
    expect(parsed).toEqual({
      version: TAB_STATE_VERSION,
      active: 1,
      tabs: [
        { kind: 'terminal', target: 'amedeo', agent: 'shell', draft: 'unsent' },
        { kind: 'chat', target: 'local', agent: 'claude' },
      ],
    });
  });

  it('opens the terminal of a tab saved by a version that had only that pane', () => {
    const tab = (extra: object) => parseSavedState(JSON.stringify({ version: TAB_STATE_VERSION, active: 0, tabs: [{ kind: 'chat', target: 'local', agent: 'claude', ...extra }] }))!.tabs[0] as { panes?: unknown };
    expect(tab({ side: { cwd: '/tmp' } }).panes).toEqual({ terminal: true });
    expect(tab({ side: { cwd: '/tmp' }, panes: { terminal: false } }).panes).toEqual({ terminal: false });
    expect(tab({}).panes).toBeUndefined();
  });

  it('returns null for missing, broken or unknown versions', () => {
    expect(parseSavedState(null)).toBeNull();
    expect(parseSavedState('')).toBeNull();
    expect(parseSavedState('{')).toBeNull();
    expect(parseSavedState('[]')).toBeNull();
    expect(parseSavedState(JSON.stringify({ version: 99, active: 0, tabs: [] }))).toBeNull();
    expect(parseSavedState(JSON.stringify({ version: TAB_STATE_VERSION, tabs: 'no' }))).toBeNull();
  });

  it('skips tabs it cannot read and moves the active index with them', () => {
    // Arrange: the 2nd has no kind, and the 3rd has no target
    const text = JSON.stringify({
      version: TAB_STATE_VERSION,
      active: 3,
      tabs: [{ kind: 'launcher' }, { target: 'local' }, { kind: 'chat', agent: 'claude' }, { kind: 'chat', target: 'local', agent: 'claude', persistent: 'yes', cwd: '' }],
    });

    // Act
    const parsed = parseSavedState(text);

    // Assert: an unreadable persistent and an empty cwd are dropped
    expect(parsed).toEqual({ version: TAB_STATE_VERSION, active: 1, tabs: [{ kind: 'launcher' }, { kind: 'chat', target: 'local', agent: 'claude' }] });
  });

  it('drops the active index when the active tab could not be read', () => {
    const text = JSON.stringify({ version: TAB_STATE_VERSION, active: 0, tabs: [{ kind: 'nope' }, { kind: 'launcher' }] });
    expect(parseSavedState(text)?.active).toBeNull();
  });
});

describe('restorableTabs', () => {
  it('drops tabs whose target or agent is no longer available and keeps the active index on the same tab', () => {
    // Arrange
    const state: SavedState = {
      version: TAB_STATE_VERSION,
      active: 2,
      tabs: [
        { kind: 'chat', target: 'gone', agent: 'claude' },
        { kind: 'chat', target: 'york', agent: 'codex' },
        { kind: 'terminal', target: 'york', agent: 'shell' },
        { kind: 'launcher' },
      ],
    };

    // Act
    const result = restorableTabs(state, targets);

    // Assert
    expect(result.tabs).toEqual([{ kind: 'terminal', target: 'york', agent: 'shell' }, { kind: 'launcher' }]);
    expect(result.active).toBe(0);
    expect(result.dropped).toHaveLength(2);
  });

  it('turns a persistent tab into a normal one when the target is not ssh any more', () => {
    // Arrange
    const state: SavedState = { version: TAB_STATE_VERSION, active: 0, tabs: [{ kind: 'chat', target: 'york', agent: 'claude', persistent: true, attach: 'p-1', resume: 'r-1' }] };

    // Act
    const result = restorableTabs(state, targets);

    // Assert
    expect(result.tabs).toEqual([{ kind: 'chat', target: 'york', agent: 'claude', persistent: undefined, attach: undefined, resume: 'r-1' }]);
  });

  it('keeps a project tab on this machine and on ssh targets, not on Kubernetes', () => {
    const tab = { kind: 'chat', target: 'local', agent: 'claude', project: true } as const;
    const state: SavedState = { version: TAB_STATE_VERSION, active: null, tabs: [tab, { ...tab, target: 'amedeo' }, { ...tab, target: 'york' }] };
    expect(restorableTabs(state, targets).tabs).toEqual([tab, { ...tab, target: 'amedeo' }, { ...tab, target: 'york', project: undefined }]);
  });

  it('keeps a persistent tab on an ssh target', () => {
    const state: SavedState = { version: TAB_STATE_VERSION, active: null, tabs: [{ kind: 'chat', target: 'amedeo', agent: 'claude', persistent: true, attach: 'p-1' }] };
    expect(restorableTabs(state, targets).tabs).toEqual(state.tabs);
  });
});

describe('needsTargetConfig', () => {
  it('is true only when a saved tab uses a target other than local', () => {
    // Arrange
    const localOnly: SavedState = { version: TAB_STATE_VERSION, active: 0, tabs: [{ kind: 'launcher' }, { kind: 'chat', target: 'local', agent: 'claude' }, { kind: 'terminal', target: 'local', agent: 'shell' }] };
    const withRemote: SavedState = { ...localOnly, tabs: [...localOnly.tabs, { kind: 'terminal', target: 'amedeo', agent: 'shell' }] };

    // Act / Assert
    expect(needsTargetConfig(localOnly)).toBe(false);
    expect(needsTargetConfig(withRemote)).toBe(true);
    expect(needsTargetConfig({ version: TAB_STATE_VERSION, active: null, tabs: [] })).toBe(false);
  });
});

describe('SaveScheduler', () => {
  function setup(save: () => Promise<void> | void = () => {}) {
    vi.useFakeTimers();
    const scheduler = new SaveScheduler(save, { delayMs: 1000, maxWaitMs: 5000, now: () => Date.now() });
    return scheduler;
  }

  it('saves once after the changes settle', async () => {
    // Arrange
    const save = vi.fn();
    const scheduler = setup(save);

    // Act
    scheduler.schedule();
    await vi.advanceTimersByTimeAsync(500);
    scheduler.schedule();
    await vi.advanceTimersByTimeAsync(999);

    // Assert: nothing is written until 1 second after the 2nd schedule
    expect(save).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(1);
    expect(save).toHaveBeenCalledTimes(1);
    vi.useRealTimers();
  });

  it('saves at least once every max wait while changes keep coming', async () => {
    // Arrange
    const save = vi.fn();
    const scheduler = setup(save);

    // Act: keeps changing every 0.5 seconds
    for (let i = 0; i < 12; i++) {
      scheduler.schedule();
      await vi.advanceTimersByTimeAsync(500);
    }

    // Assert: over 6 seconds, it has written once, at the 5-second mark
    expect(save).toHaveBeenCalledTimes(1);
    vi.useRealTimers();
  });

  it('runs saves one after another and keeps going after a failure', async () => {
    // Arrange
    const order: string[] = [];
    let release!: () => void;
    const pending = new Promise<void>((resolve) => (release = resolve));
    const save = vi
      .fn()
      .mockImplementationOnce(() => pending.then(() => { order.push('first'); }))
      .mockImplementationOnce(() => { order.push('second'); throw new Error('disk full'); })
      .mockImplementationOnce(() => { order.push('third'); });
    const scheduler = setup(save);

    // Act
    const first = scheduler.flush();
    const second = scheduler.flush();
    expect(order).toEqual([]);
    release();
    await first;
    await second;
    await scheduler.flush();

    // Assert
    expect(order).toEqual(['first', 'second', 'third']);
    vi.useRealTimers();
  });

  it('does nothing after dispose', async () => {
    // Arrange
    const save = vi.fn();
    const scheduler = setup(save);
    scheduler.schedule();

    // Act
    scheduler.dispose();
    await vi.advanceTimersByTimeAsync(10_000);
    scheduler.schedule();
    await scheduler.flush();

    // Assert
    expect(save).not.toHaveBeenCalled();
    vi.useRealTimers();
  });
});
