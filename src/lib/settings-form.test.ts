import { describe, expect, it } from 'vitest';
import {
  buildChanges,
  initialValues,
  isOverridden,
  parseBreakpoints,
  targetFromConfig,
  targetToConfig,
  validate,
  validateCommand,
  validateTargets,
  type SettingsView,
} from './settings-form';

function view(values: Record<string, unknown> | null, secretsSet: string[] = []): SettingsView {
  return {
    configPath: '/tmp/config.yaml',
    editable: true,
    readonlyReason: null,
    hasComments: false,
    backupPath: '/tmp/config.yaml.bak',
    backupExists: false,
    local: { values, secretsSet },
    overridden: [],
    overrideError: null,
    overridePending: false,
  };
}

const sample = {
  startupCommand: 'ls',
  restoreTabs: false,
  startupTab: { target: 'amedeo', mode: 'terminal', agent: 'codex' },
  targets: [
    { name: 'amedeo', ssh: 'u@h', forwardAgent: true, opBridge: { remoteHome: '/home/u' } },
    { name: 'york', kubernetes: { deployment: 'd', namespace: 'n' }, agents: ['claude'], skipPermissions: true },
  ],
  tabSummary: { enabled: true, provider: 'openai', intervalSeconds: 60 },
};

describe('settings form', () => {
  it('saves nothing when nothing changed', () => {
    const initial = initialValues(view(sample, ['tabSummary.apiKey']));
    expect(initial.apiKeyMode).toBe('direct');
    expect(buildChanges(structuredClone(initial), initial, [])).toEqual([]);
  });

  it('keeps target keys it does not edit and drops empty ones', () => {
    const t = targetFromConfig(sample.targets[0]);
    expect(targetToConfig(t)).toEqual({ name: 'amedeo', ssh: 'u@h', forwardAgent: true, opBridge: { remoteHome: '/home/u' } });
    // After switching to kubernetes, keys that are only for ssh are not written
    expect(targetToConfig({ ...t, kind: 'kubernetes', deployment: 'x' })).toEqual({ name: 'amedeo', kubernetes: { deployment: 'x' } });
    expect(targetToConfig(targetFromConfig(sample.targets[1]))).toEqual(sample.targets[1]);
  });

  it('builds set / unset changes for what was edited', () => {
    const initial = initialValues(view(sample));
    const values = structuredClone(initial);
    values.startupCommand = '';
    values.restoreTabs = '';
    values.startupTabEnabled = false;
    values.summaryInterval = '30';
    values.summaryModel = ' gpt-x ';
    values.targets = values.targets.slice(1);
    expect(buildChanges(values, initial, [])).toEqual([
      { key: 'startupCommand', op: 'unset' },
      { key: 'restoreTabs', op: 'unset' },
      { key: 'tabSummary.model', op: 'set', value: 'gpt-x' },
      { key: 'tabSummary.intervalSeconds', op: 'set', value: 30 },
      { key: 'startupTab', op: 'unset' },
      { key: 'targets', op: 'set', value: [sample.targets[1]] },
    ]);
  });

  it('writes project for the startup tab only when it is turned off', () => {
    const initial = initialValues(view({ targets: sample.targets }));
    const change = (patch: Partial<typeof initial>) => buildChanges({ ...structuredClone(initial), startupTabEnabled: true, ...patch }, initial, [])[0];
    const local = { target: 'local', mode: 'chat', agent: 'claude' };
    expect(change({})).toEqual({ key: 'startupTab', op: 'set', value: local });
    expect(change({ startupTabTarget: 'amedeo', startupTabAgent: 'codex' })).toEqual({ key: 'startupTab', op: 'set', value: { target: 'amedeo', mode: 'chat', agent: 'codex' } });
    expect(change({ startupTabProject: false })).toEqual({ key: 'startupTab', op: 'set', value: { ...local, project: false } });
    const saved = initialValues(view({ startupTab: { ...local, project: false } }));
    expect(saved.startupTabProject).toBe(false);
    expect(buildChanges(structuredClone(saved), saved, [])).toEqual([]);
  });

  it('edits the projects folder and refuses a relative path', () => {
    const initial = initialValues(view({ projects: { dir: '~/p' } }));
    expect(initial.projectsDir).toBe('~/p');
    expect(buildChanges({ ...initial, projectsDir: ' /tmp/p ' }, initial, [])).toEqual([{ key: 'projects.dir', op: 'set', value: '/tmp/p' }]);
    expect(buildChanges({ ...initial, projectsDir: '' }, initial, [])).toEqual([{ key: 'projects.dir', op: 'unset' }]);
    expect(buildChanges({ ...initial, projectsIndexDir: '~/i' }, initial, [])).toEqual([{ key: 'projects.indexDir', op: 'set', value: '~/i' }]);
    expect(buildChanges({ ...initial, confirmSubagents: 'always' }, initial, [])).toEqual([{ key: 'projects.confirmSubagents', op: 'set', value: 'always' }]);
    expect(buildChanges({ ...initial, maxSubagents: '2' }, initial, [])).toEqual([{ key: 'projects.maxSubagents', op: 'set', value: 2 }]);
    expect(validate({ ...initial, maxSubagents: '17' }, initial, [])).toHaveProperty(['projects.maxSubagents']);
    expect(validate({ ...initial, projectsDir: 'p' }, initial, [])).toHaveProperty(['projects.dir']);
    expect(validate({ ...initial, projectsDir: 'C:\\p' }, initial, [])).toEqual({});
  });

  it('switches the two notifications separately', () => {
    const initial = initialValues(view({ notifications: { waiting: true, finished: false } }));
    expect([initial.notifyWaiting, initial.notifyFinished]).toEqual(['true', 'false']);
    const values = structuredClone(initial);
    values.notifyWaiting = 'false';
    values.notifyFinished = '';
    expect(buildChanges(values, initial, [])).toEqual([
      { key: 'notifications.waiting', op: 'set', value: false },
      { key: 'notifications.finished', op: 'unset' },
    ]);
  });

  it('writes the tab bar position, and removes it for the default', () => {
    const initial = initialValues(view({ tabPosition: 'left' }));
    expect(initial.tabPosition).toBe('left');
    expect(buildChanges({ ...initial, tabPosition: 'responsive' }, initial, [])).toEqual([{ key: 'tabPosition', op: 'set', value: 'responsive' }]);
    expect(buildChanges({ ...initial, tabPosition: '' }, initial, [])).toEqual([{ key: 'tabPosition', op: 'unset' }]);
  });

  it('sends the API key only when typed or removed, never when overridden', () => {
    const initial = initialValues(view({}));
    expect(initial.apiKeyMode).toBe('op');
    const values = structuredClone(initial);
    values.apiKeyInput = 'typed-in-op-mode';
    expect(buildChanges(values, initial, [])).toEqual([]);
    values.apiKeyMode = 'direct';
    expect(buildChanges(values, initial, [])).toEqual([{ key: 'tabSummary.apiKey', op: 'set', value: 'typed-in-op-mode' }]);
    expect(buildChanges(values, initial, ['tabSummary.apiKey'])).toEqual([]);
    expect(buildChanges(values, initial, ['tabSummary'])).toEqual([]);
  });

  it('reset removes a command key that is present but empty', () => {
    const initial = initialValues(view({ config_override_command: '' }));
    expect(buildChanges(structuredClone(initial), initial, [])).toEqual([]);
    const values = structuredClone(initial);
    values.clearOverrideCommand = true;
    expect(buildChanges(values, initial, [])).toEqual([{ key: 'config_override_command', op: 'unset' }]);
  });

  it('validates only what changed', () => {
    expect(validateCommand('op read "x')).toBeTruthy();
    expect(validateTargets([{ ...targetFromConfig({ name: 'local', ssh: 'h' }) }])).toContain('reserved');
    expect(validateTargets([targetFromConfig({ name: 'a', ssh: '-oProxyCommand=x' })])).toContain('cannot start');
    expect(validateTargets([targetFromConfig({ name: 'a', kubernetes: {} })])).toContain('deployment');
    expect(validateTargets([{ ...targetFromConfig({ name: 'a', ssh: 'h' }), agents: ['claude', 'shell'] }])).toContain('Shell');
    const initial = initialValues(view({ tabSummary: { intervalSeconds: 'oops' } }));
    expect(validate(structuredClone(initial), initial, [])).toEqual({});
    const values = structuredClone(initial);
    values.summaryInterval = 'x';
    expect(Object.keys(validate(values, initial, []))).toEqual(['tabSummary.intervalSeconds']);
  });

  it('treats a parent key as covering its children', () => {
    expect(isOverridden(['tabSummary'], 'tabSummary.apiKey')).toBe(true);
    expect(isOverridden(['tabSummary.apiKey'], 'tabSummary.model')).toBe(false);
    // A value with an overridden child cannot be rewritten as a whole
    expect(isOverridden(['startupTab.agent'], 'startupTab')).toBe(true);
    expect(isOverridden(['startupTab.agent'], 'startupTabX')).toBe(false);
  });
});

describe('pane breakpoints', () => {
  it('parses commas or spaces, and an empty field as never splitting', () => {
    // Act / Assert
    expect(parseBreakpoints('1100, 1800 2400')).toEqual({ ok: true, value: [1100, 1800, 2400] });
    expect(parseBreakpoints('  ')).toEqual({ ok: true, value: [] });
  });

  it('rejects what the Rust side (panes.rs) rejects', () => {
    // Act / Assert
    expect(parseBreakpoints('0').ok).toBe(false);
    expect(parseBreakpoints('1.5').ok).toBe(false);
    expect(parseBreakpoints('abc').ok).toBe(false);
    expect(parseBreakpoints('1 2 3 4').ok).toBe(false);
    expect(parseBreakpoints('1200, 1100').ok).toBe(false);
    expect(parseBreakpoints('1100, 1100').ok).toBe(false);
  });

  it('shows the default when the file has no panes, and writes only what changed', () => {
    // Arrange
    const initial = initialValues(view({}));
    const values = { ...initial, paneColumns: '1100', paneRows: '800' };

    // Act
    const changes = buildChanges(values, initial, []);

    // Assert
    expect(initial.paneColumns).toBe('');
    expect(initial.paneRows).toBe('');
    expect(buildChanges(initial, initial, [])).toEqual([]);
    expect(changes).toEqual([
      { key: 'panes.columnBreakpoints', op: 'set', value: [1100] },
      { key: 'panes.rowBreakpoints', op: 'set', value: [800] },
    ]);
  });

  it('sets, clears and checks the widths of the tool panes', () => {
    const initial = initialValues(view({ toolPanes: { previewMinWidth: 900 } }));
    expect(initial.toolPanes).toEqual({ terminalMinWidth: '', previewMinWidth: '900', filesMinWidth: '', listsMinWidth: '' });
    expect(buildChanges(initial, initial, [])).toEqual([]);
    const values = { ...initial, toolPanes: { ...initial.toolPanes, terminalMinWidth: '0', previewMinWidth: '' } };
    expect(buildChanges(values, initial, [])).toEqual([
      { key: 'toolPanes.terminalMinWidth', op: 'set', value: 0 },
      { key: 'toolPanes.previewMinWidth', op: 'unset' },
    ]);
    const bad = { ...initial, toolPanes: { ...initial.toolPanes, filesMinWidth: '-1' } };
    expect(validate(bad, initial, [])['toolPanes.filesMinWidth']).toBeTruthy();
  });

  it('reports a bad value and leaves it out of the changes', () => {
    // Arrange
    const initial = initialValues(view({ panes: { columnBreakpoints: [1200] } }));
    const values = { ...initial, paneColumns: '1300, 1200' };

    // Act / Assert
    expect(initial.paneColumns).toBe('1200');
    expect(validate(values, initial, [])['panes.columnBreakpoints']).toMatch(/ascending/);
    expect(buildChanges(values, initial, [])).toEqual([]);
  });
});
