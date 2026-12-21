import { describe, expect, it } from 'vitest';
import {
  buildChanges,
  initialValues,
  isOverridden,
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
