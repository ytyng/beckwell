// Form logic for the Settings screen (CYBERNEURA-DEV-1302): loaded values → form values → save patch.
// It depends on neither Tauri nor the DOM, so it is tested directly in vitest (settings-form.test.ts).
// The backend (src-tauri/src/settings.rs) limits the keys that may be changed with `EDITABLE_KEYS`, and before saving
// it validates the whole config again with Config and build_targets. The validation here is for showing errors next to fields before sending.

import { ALL_AGENTS, CHAT_AGENTS, LOCAL_TARGET, projectUnavailable, type Agent } from './tab-spec';
import { DEFAULT_PANE_BREAKPOINTS, MAX_SPLITS } from './pane-layout';
import { DEFAULT_TOOL_PANE_WIDTHS, type ToolPaneWidths } from './tool-panes';

export const CONFIG_OVERRIDE_COMMAND_KEY = 'config_override_command';

/// One field of a save request (FieldChange in settings.rs)
export type FieldChange = { key: string; op: 'set'; value: unknown } | { key: string; op: 'unset' };

export interface SettingsView {
  configPath: string;
  editable: boolean;
  readonlyReason: string | null;
  hasComments: boolean;
  backupPath: string;
  backupExists: boolean;
  /// Values from the local config.yaml (secrets removed)
  local: { values: Record<string, unknown> | null; secretsSet: string[] };
  /// Keys whose values come from config_override_command
  overridden: string[];
  overrideError: string | null;
  overridePending: boolean;
}

export type SaveOutcome =
  | { status: 'saved'; path: string; changed: boolean; backup_created: string | null }
  | { status: 'needs_comment_confirmation' };

export const PROVIDERS = [
  { value: '', label: 'Default (Claude Code)' },
  { value: 'claude-code', label: 'Claude Code (CLI)' },
  { value: 'codex', label: 'Codex (CLI)' },
  { value: 'fm', label: 'On-device (fm)' },
  { value: 'openai', label: 'OpenAI API' },
  { value: 'anthropic', label: 'Anthropic API' },
];

export const CONFIRM_POLICIES = [
  { value: '', label: 'Default (a new folder)' },
  { value: 'new-folder', label: 'When a project uses a folder for the first time' },
  { value: 'always', label: 'Every time one starts' },
  { value: 'never', label: 'Never' },
];

export const DISPLAYS = [
  { value: '', label: 'Default (tooltip)' },
  { value: 'tooltip', label: 'Tooltip' },
  { value: 'bar', label: 'Bar under the tabs' },
];

export const TAB_POSITIONS = [
  { value: '', label: 'Default (top, or left when there are many tabs)' },
  { value: 'top', label: 'Top' },
  { value: 'left', label: 'Left' },
  { value: 'responsive', label: 'Top, or left when there are many tabs' },
];

export const AGENTS: Agent[] = ALL_AGENTS;

/// What can be written in a target's `agents` (`shell` cannot: build_targets rejects it. A bare shell can always be opened)
export const TARGET_AGENTS: Agent[] = CHAT_AGENTS;

export const OP_COMMAND_EXAMPLE = 'op read "op://<vault>/<item>/<field>"';

/// YAML to put in that 1Password field (merged into config.yaml)
export const OVERRIDE_YAML_TEMPLATE = 'tabSummary:\n  apiKey: sk-...\n';

/// Boolean fields: '' = not set (default) / 'true' / 'false'
export type Toggle = '' | 'true' | 'false';

/// The form for one target. Keys the form does not handle (`opBridge` etc.) go in `extra` and are written back as they are
export interface TargetForm {
  name: string;
  kind: 'ssh' | 'kubernetes';
  ssh: string;
  kubeconfig: string;
  context: string;
  namespace: string;
  deployment: string;
  container: string;
  workingDirectory: string;
  /// null = omitted (both claude and codex)
  agents: Agent[] | null;
  skipPermissions: boolean;
  forwardAgent: boolean;
  avatar: string;
  extra: Record<string, unknown>;
}

export interface FormValues {
  startupCommand: string;
  workingDirectory: string;
  restoreTabs: Toggle;
  startupTabEnabled: boolean;
  startupTabTarget: string;
  startupTabMode: 'chat' | 'terminal';
  startupTabAgent: Agent;
  startupTabProject: boolean;
  targets: TargetForm[];
  summaryEnabled: Toggle;
  summaryProvider: string;
  summaryDisplay: string;
  summaryModel: string;
  summaryCommand: string;
  summaryInterval: string;
  tabPosition: string;
  /// Split panes (panes): numbers separated by commas or spaces. Empty means never split (an empty list)
  paneColumns: string;
  paneRows: string;
  /// The window widths of the tool panes (toolPanes). Empty means the default
  toolPanes: Record<keyof ToolPaneWidths, string>;
  notifyWaiting: Toggle;
  notifyFinished: Toggle;
  projectsDir: string;
  maxSubagents: string;
  confirmSubagents: string;
  projectsIndexDir: string;
  apiKeyMode: 'op' | 'direct';
  apiKeyInput: string;
  removeApiKey: boolean;
  overrideCommand: string;
  /// Reset was pressed: remove config_override_command from the file (also when it is left with an empty or invalid value)
  clearOverrideCommand: boolean;
  /// Whether the file had a config_override_command key when it was loaded
  overrideCommandPresent: boolean;
}

const str = (value: unknown) => (typeof value === 'string' ? value : '');
const obj = (value: unknown): Record<string, unknown> =>
  value && typeof value === 'object' && !Array.isArray(value) ? (value as Record<string, unknown>) : {};
const toggle = (value: unknown): Toggle => (value === true ? 'true' : value === false ? 'false' : '');

const TARGET_KEYS = ['name', 'ssh', 'kubernetes', 'workingDirectory', 'agents', 'skipPermissions', 'forwardAgent', 'avatar'];

export function targetFromConfig(value: unknown): TargetForm {
  const t = obj(value);
  const k8s = obj(t.kubernetes);
  const extra: Record<string, unknown> = {};
  for (const [key, v] of Object.entries(t)) if (!TARGET_KEYS.includes(key)) extra[key] = v;
  return {
    name: str(t.name),
    kind: t.kubernetes ? 'kubernetes' : 'ssh',
    ssh: str(t.ssh),
    kubeconfig: str(k8s.kubeconfig),
    context: str(k8s.context),
    namespace: str(k8s.namespace),
    deployment: str(k8s.deployment),
    container: str(k8s.container),
    workingDirectory: str(t.workingDirectory),
    agents: Array.isArray(t.agents) ? (t.agents.filter((a) => TARGET_AGENTS.includes(a as Agent)) as Agent[]) : null,
    skipPermissions: t.skipPermissions === true,
    forwardAgent: t.forwardAgent === true,
    avatar: str(t.avatar),
    extra,
  };
}

/// The form written to config.yaml. Empty fields are not written (null is not written either)
export function targetToConfig(t: TargetForm): Record<string, unknown> {
  const out: Record<string, unknown> = { name: t.name.trim() };
  const put = (key: string, value: string) => {
    if (value.trim() !== '') out[key] = value.trim();
  };
  if (t.kind === 'ssh') {
    put('ssh', t.ssh);
  } else {
    const k8s: Record<string, unknown> = {};
    for (const key of ['kubeconfig', 'context', 'namespace', 'deployment', 'container'] as const) {
      if (t[key].trim() !== '') k8s[key] = t[key].trim();
    }
    out.kubernetes = k8s;
  }
  put('workingDirectory', t.workingDirectory);
  if (t.agents !== null) out.agents = [...t.agents];
  if (t.skipPermissions) out.skipPermissions = true;
  if (t.kind === 'ssh' && t.forwardAgent) out.forwardAgent = true;
  put('avatar', t.avatar);
  // Keys that are only for ssh (opBridge) are dropped when switching to kubernetes (because build_targets rejects them)
  for (const [key, value] of Object.entries(t.extra)) {
    if (t.kind === 'kubernetes' && key === 'opBridge') continue;
    out[key] = value;
  }
  return out;
}

export function emptyTarget(): TargetForm {
  return targetFromConfig({ name: '' });
}

/// Why the startup tab cannot be a project tab; '' when it can
export function startupProjectUnavailable(values: FormValues): string {
  const name = values.startupTabTarget;
  const kind = name === LOCAL_TARGET ? 'local' : values.targets.find((t) => t.name.trim() === name)?.kind;
  return projectUnavailable(values.startupTabMode, values.startupTabAgent, kind && { name, kind, agents: [], skipPermissions: false });
}

/// `project` is written only when it is turned off: versions before it refuse a startupTab with an unknown key
function startupTabToConfig(values: FormValues): Record<string, unknown> {
  return { target: values.startupTabTarget, mode: values.startupTabMode, agent: values.startupTabAgent, ...(values.startupTabProject ? {} : { project: false }) };
}

const TOOL_PANE_KEYS = Object.keys(DEFAULT_TOOL_PANE_WIDTHS) as (keyof ToolPaneWidths)[];

const numberText = (value: unknown) => (typeof value === 'number' ? String(value) : '');

export function initialValues(view: SettingsView): FormValues {
  const v = view.local.values ?? {};
  const startupTab = obj(v.startupTab);
  const summary = obj(v.tabSummary);
  const notifications = obj(v.notifications);
  const apiKeySet = view.local.secretsSet.includes('tabSummary.apiKey');
  return {
    startupCommand: str(v.startupCommand),
    workingDirectory: str(v.workingDirectory),
    restoreTabs: toggle(v.restoreTabs),
    startupTabEnabled: v.startupTab !== undefined && v.startupTab !== null,
    startupTabTarget: str(startupTab.target) || 'local',
    startupTabMode: startupTab.mode === 'terminal' ? 'terminal' : 'chat',
    startupTabAgent: AGENTS.includes(startupTab.agent as Agent) ? (startupTab.agent as Agent) : 'claude',
    startupTabProject: startupTab.project !== false,
    targets: Array.isArray(v.targets) ? v.targets.map(targetFromConfig) : [],
    summaryEnabled: toggle(summary.enabled),
    summaryProvider: str(summary.provider),
    summaryDisplay: str(summary.display),
    summaryModel: str(summary.model),
    summaryCommand: str(summary.command),
    summaryInterval: typeof summary.intervalSeconds === 'number' ? String(summary.intervalSeconds) : '',
    tabPosition: str(v.tabPosition),
    paneColumns: breakpointsText(obj(v.panes).columnBreakpoints, DEFAULT_PANE_BREAKPOINTS.columnBreakpoints),
    paneRows: breakpointsText(obj(v.panes).rowBreakpoints, DEFAULT_PANE_BREAKPOINTS.rowBreakpoints),
    toolPanes: Object.fromEntries(TOOL_PANE_KEYS.map((key) => [key, numberText(obj(v.toolPanes)[key])])) as FormValues['toolPanes'],
    notifyWaiting: toggle(notifications.waiting),
    notifyFinished: toggle(notifications.finished),
    projectsDir: str(obj(v.projects).dir),
    projectsIndexDir: str(obj(v.projects).indexDir),
    confirmSubagents: str(obj(v.projects).confirmSubagents),
    maxSubagents: typeof obj(v.projects).maxSubagents === 'number' ? String(obj(v.projects).maxSubagents) : '',
    // People who keep the key in the file are shown that state; everyone else is pointed to 1Password first
    apiKeyMode: apiKeySet ? 'direct' : 'op',
    apiKeyInput: '',
    removeApiKey: false,
    overrideCommand: str(v[CONFIG_OVERRIDE_COMMAND_KEY]),
    clearOverrideCommand: false,
    overrideCommandPresent: CONFIG_OVERRIDE_COMMAND_KEY in v,
  };
}

/// Shows the default when the file does not set it (an empty field means "never split", so it cannot stand for the default)
function breakpointsText(value: unknown, fallback: number[]): string {
  return (Array.isArray(value) ? value : fallback).join(', ');
}

/// Pane breakpoints ("1100, 1800"), separated by commas or spaces. Empty is an empty list (never split). The same rules as panes.rs in Rust
export function parseBreakpoints(text: string): { ok: true; value: number[] } | { ok: false; message: string } {
  const values = text
    .split(/[\s,]+/)
    .filter((part) => part !== '')
    .map(Number);
  if (values.some((value) => !Number.isInteger(value) || value <= 0)) return { ok: false, message: 'Use whole numbers greater than 0' };
  if (values.length > MAX_SPLITS - 1) return { ok: false, message: `Up to ${MAX_SPLITS - 1} values` };
  if (values.some((value, i) => i > 0 && value <= values[i - 1])) return { ok: false, message: 'List the values in ascending order' };
  return { ok: true, value: values };
}

/// Whether the value of `field` comes from config_override_command (the same rule as is_overridden in settings.rs).
/// true even if only a child is overridden (because `startupTab` / `targets` are rewritten as a whole)
export function isOverridden(overridden: string[], field: string): boolean {
  return overridden.some((key) => key === field || field.startsWith(`${key}.`) || key.startsWith(`${field}.`));
}

export function validateCommand(text: string): string | null {
  const value = text.trim();
  if (value === '') return null;
  if (/[\r\n\0]/.test(value)) return 'The command must be a single line';
  let quote: string | null = null;
  for (let i = 0; i < value.length; i++) {
    const c = value[i];
    if (quote === null) {
      if (c === '\\') i++;
      else if (c === '"' || c === "'") quote = c;
    } else if (c === quote) {
      quote = null;
    } else if (quote === '"' && c === '\\') {
      i++;
    }
  }
  return quote === null ? null : 'The command has an unclosed quote';
}

export function validateTargets(targets: TargetForm[]): string | null {
  const names = new Set<string>();
  for (const [i, t] of targets.entries()) {
    const label = t.name.trim() || `#${i + 1}`;
    const name = t.name.trim();
    if (name === '') return `Connection ${label}: enter a name`;
    if (name === 'local') return `Connection ${label}: "local" is reserved for this Mac`;
    if (names.has(name)) return `Connection ${label}: the name is used twice`;
    names.add(name);
    if (t.kind === 'ssh') {
      if (t.ssh.trim() === '') return `Connection ${label}: enter the ssh destination (user@host)`;
      if (t.ssh.trim().startsWith('-')) return `Connection ${label}: the ssh destination cannot start with "-"`;
    } else if (t.deployment.trim() === '') {
      return `Connection ${label}: enter the deployment`;
    }
    if (t.agents !== null && t.agents.length === 0) return `Connection ${label}: choose at least one agent`;
    if (t.agents?.includes('shell')) return `Connection ${label}: Shell cannot be listed in agents (it is always available)`;
  }
  return null;
}

/// Errors for fields the user changed (excluding fields that come from the override)
export function validate(values: FormValues, initial: FormValues, overridden: string[]): Record<string, string> {
  const errors: Record<string, string> = {};
  const add = (field: string, changed: boolean, message: string | null) => {
    if (changed && message !== null && !isOverridden(overridden, field)) errors[field] = message;
  };
  add(
    CONFIG_OVERRIDE_COMMAND_KEY,
    values.overrideCommand.trim() !== initial.overrideCommand.trim(),
    validateCommand(values.overrideCommand),
  );
  for (const [key, now, before] of [
    ['projects.dir', values.projectsDir.trim(), initial.projectsDir.trim()],
    ['projects.indexDir', values.projectsIndexDir.trim(), initial.projectsIndexDir.trim()],
  ] as const) {
    // C:\\ and the like are absolute on Windows. The backend checks it again for the platform it runs on
    add(key, now !== before, now === '' || /^(\/|~\/|[A-Za-z]:[\\/])/.test(now) ? null : 'Use an absolute path or one starting with ~/');
  }
  const maxSubagents = values.maxSubagents.trim();
  add(
    'projects.maxSubagents',
    maxSubagents !== initial.maxSubagents.trim(),
    maxSubagents === '' || (/^\d+$/.test(maxSubagents) && Number(maxSubagents) >= 1 && Number(maxSubagents) <= 16) ? null : 'Enter a number from 1 to 16',
  );
  const interval = values.summaryInterval.trim();
  add(
    'tabSummary.intervalSeconds',
    interval !== initial.summaryInterval.trim(),
    interval === '' || /^\d+$/.test(interval) ? null : 'Enter whole seconds (15 or more)',
  );
  for (const [key, now, before] of [
    ['panes.columnBreakpoints', values.paneColumns, initial.paneColumns],
    ['panes.rowBreakpoints', values.paneRows, initial.paneRows],
  ] as const) {
    const parsed = parseBreakpoints(now);
    add(key, now.trim() !== before.trim(), parsed.ok ? null : parsed.message);
  }
  for (const key of TOOL_PANE_KEYS) {
    const now = values.toolPanes[key].trim();
    add(`toolPanes.${key}`, now !== initial.toolPanes[key].trim(), now === '' || /^\d{1,5}$/.test(now) ? null : 'Enter a whole number (0: never)');
  }
  if (values.apiKeyMode === 'direct' && values.apiKeyInput.trim() !== '' && /\s/.test(values.apiKeyInput.trim())) {
    add('tabSummary.apiKey', true, 'The API key has no spaces');
  }
  const targetsChanged =
    JSON.stringify(values.targets.map(targetToConfig)) !== JSON.stringify(initial.targets.map(targetToConfig));
  add('targets', targetsChanged, validateTargets(values.targets));
  return errors;
}

function text(key: string, now: string, before: string): FieldChange | null {
  const a = now.trim();
  if (a === before.trim()) return null;
  return a === '' ? { key, op: 'unset' } : { key, op: 'set', value: a };
}

function flag(key: string, now: Toggle, before: Toggle): FieldChange | null {
  if (now === before) return null;
  return now === '' ? { key, op: 'unset' } : { key, op: 'set', value: now === 'true' };
}

/// Save patch: only the fields that changed since loading. Fields that come from the override are not included
export function buildChanges(values: FormValues, initial: FormValues, overridden: string[]): FieldChange[] {
  const changes: (FieldChange | null)[] = [
    text('startupCommand', values.startupCommand, initial.startupCommand),
    text('workingDirectory', values.workingDirectory, initial.workingDirectory),
    flag('restoreTabs', values.restoreTabs, initial.restoreTabs),
    text('tabPosition', values.tabPosition, initial.tabPosition),
    flag('notifications.waiting', values.notifyWaiting, initial.notifyWaiting),
    flag('notifications.finished', values.notifyFinished, initial.notifyFinished),
    text('projects.dir', values.projectsDir, initial.projectsDir),
    text('projects.indexDir', values.projectsIndexDir, initial.projectsIndexDir),
    text('projects.confirmSubagents', values.confirmSubagents, initial.confirmSubagents),
    flag('tabSummary.enabled', values.summaryEnabled, initial.summaryEnabled),
    text('tabSummary.provider', values.summaryProvider, initial.summaryProvider),
    text('tabSummary.display', values.summaryDisplay, initial.summaryDisplay),
    text('tabSummary.model', values.summaryModel, initial.summaryModel),
    text('tabSummary.command', values.summaryCommand, initial.summaryCommand),
  ];
  const maxSubagents = values.maxSubagents.trim();
  if (maxSubagents !== initial.maxSubagents.trim()) {
    changes.push(maxSubagents === '' ? { key: 'projects.maxSubagents', op: 'unset' } : { key: 'projects.maxSubagents', op: 'set', value: Number(maxSubagents) });
  }
  const interval = values.summaryInterval.trim();
  if (interval !== initial.summaryInterval.trim()) {
    changes.push(
      interval === ''
        ? { key: 'tabSummary.intervalSeconds', op: 'unset' }
        : { key: 'tabSummary.intervalSeconds', op: 'set', value: Number(interval) },
    );
  }
  for (const [key, now, before] of [
    ['panes.columnBreakpoints', values.paneColumns, initial.paneColumns],
    ['panes.rowBreakpoints', values.paneRows, initial.paneRows],
  ] as const) {
    const parsed = parseBreakpoints(now);
    if (now.trim() !== before.trim() && parsed.ok) changes.push({ key, op: 'set', value: parsed.value });
  }
  for (const key of TOOL_PANE_KEYS) {
    const now = values.toolPanes[key].trim();
    if (now === initial.toolPanes[key].trim()) continue;
    changes.push(now === '' ? { key: `toolPanes.${key}`, op: 'unset' } : { key: `toolPanes.${key}`, op: 'set', value: Number(now) });
  }
  const tab = (v: FormValues) => (v.startupTabEnabled ? JSON.stringify(startupTabToConfig(v)) : '');
  if (tab(values) !== tab(initial)) {
    changes.push(
      values.startupTabEnabled
        ? {
            key: 'startupTab',
            op: 'set',
            value: startupTabToConfig(values),
          }
        : { key: 'startupTab', op: 'unset' },
    );
  }
  const targets = values.targets.map(targetToConfig);
  if (JSON.stringify(targets) !== JSON.stringify(initial.targets.map(targetToConfig))) {
    changes.push(targets.length === 0 ? { key: 'targets', op: 'unset' } : { key: 'targets', op: 'set', value: targets });
  }
  if (values.removeApiKey) {
    changes.push({ key: 'tabSummary.apiKey', op: 'unset' });
  } else if (values.apiKeyMode === 'direct' && values.apiKeyInput.trim() !== '') {
    changes.push({ key: 'tabSummary.apiKey', op: 'set', value: values.apiKeyInput.trim() });
  }
  const command = values.overrideCommand.trim();
  if (command === '' && values.clearOverrideCommand) {
    if (initial.overrideCommandPresent) changes.push({ key: CONFIG_OVERRIDE_COMMAND_KEY, op: 'unset' });
  } else {
    changes.push(text(CONFIG_OVERRIDE_COMMAND_KEY, values.overrideCommand, initial.overrideCommand));
  }
  return changes.filter((c): c is FieldChange => c !== null && !isOverridden(overridden, c.key));
}
