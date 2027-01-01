<script lang="ts">
  // The Settings screen for editing config.yaml in a GUI (CYBERNEURA-DEV-1302).
  // The rules (write only the local file / override values are read-only and not written back /
  // confirm comments once / .bak before the first overwrite / validate the whole config before saving) are
  // in src-tauri/src/settings.rs. See also the "Settings screen" section in CLAUDE.md.
  import { onMount } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import {
    AGENTS,
    TARGET_AGENTS,
    CONFIRM_POLICIES,
    DISPLAYS,
    TAB_POSITIONS,
    OP_COMMAND_EXAMPLE,
    OVERRIDE_YAML_TEMPLATE,
    PROVIDERS,
    buildChanges,
    emptyTarget,
    initialValues,
    isOverridden,
    startupProjectUnavailable,
    validate,
    type FormValues,
    type SaveOutcome,
    type SettingsView,
    type Toggle,
  } from './settings-form';
  import { AGENT_LABELS, CHAT_AGENTS } from './tab-spec';
  import { DEFAULT_TOOL_PANE_WIDTHS } from './tool-panes';

  interface Props {
    onClose: () => void;
    /// Called after saving (to reload things like the target list). keys are the items that changed
    onSaved?: (keys: string[]) => void;
    /** About or Third-Party Licenses is shown above this screen: leave the keys to it (the edits stay) */
    suspended?: boolean;
  }

  let { onClose, onSaved, suspended = false }: Props = $props();

  // When the screen above closes, take the focus back (it would otherwise fall to the body, where a
  // chat tab's Esc stops the response)
  let wasSuspended = false;
  $effect(() => {
    if (wasSuspended && !suspended) dialog?.focus();
    wasSuspended = suspended;
  });

  let view = $state<SettingsView | null>(null);
  let loadError = $state<string | null>(null);
  let initial = $state<FormValues | null>(null);
  const TOOL_PANE_FIELDS = [
    { key: 'terminalMinWidth', label: 'Terminal' },
    { key: 'previewMinWidth', label: 'File preview (narrower: a window of its own)' },
    { key: 'filesMinWidth', label: 'Files of a project' },
    { key: 'listsMinWidth', label: 'Sub-agents and background processes, while there are any' },
  ] as const;

  let values = $state<FormValues | null>(null);
  let saving = $state(false);
  let loadingOverride = $state(false);
  let saveError = $state<string | null>(null);
  let confirmComments = $state(false);
  let confirmDiscard = $state(false);
  let testing = $state(false);
  let testResult = $state<{ ok: boolean; text: string } | null>(null);
  let notice = $state<string | null>(null);
  let dialog = $state<HTMLDivElement | null>(null);

  const OVERRIDDEN_NOTE = 'Overridden by 1Password (config_override_command)';
  const OVERRIDE_PENDING_NOTE = 'Locked until config_override_command has been loaded (it may provide this value)';
  const OVERRIDE_UNKNOWN_NOTE =
    'Locked: config_override_command failed, so it is not known whether it provides this value. Fix the command, then press Retry';

  /// Run config_override_command and wait only when `loadOverride` is true
  /// (by default only the cached result is used, so that it opens right away even if the command hangs)
  async function load(loadOverride = false) {
    loadError = null;
    try {
      const settings = await invoke<SettingsView>('get_settings', { loadOverride });
      view = settings;
      initial = initialValues(settings);
      values = initialValues(settings);
    } catch (e) {
      loadError = String(e);
    }
  }

  onMount(() => {
    // Move focus into the screen. Key handling in chat tabs (Esc stopping the response, etc.)
    // ignores keys when focus is outside the tab
    dialog?.focus();
    void load();
  });

  const overridden = $derived(view?.overridden ?? []);
  const locked = (field: string) => !view?.editable || isOverridden(overridden, field);
  const errors = $derived(values && initial ? validate(values, initial, overridden) : {});
  const changes = $derived(values && initial ? buildChanges(values, initial, overridden) : []);
  const dirty = $derived(changes.length > 0);
  const apiKeySet = $derived(view?.local.secretsSet.includes('tabSummary.apiKey') ?? false);
  const targetNames = $derived(['local', ...(values?.targets.map((t) => t.name.trim()).filter((n) => n !== '') ?? [])]);

  function noteFor(field: string): string | null {
    if (!isOverridden(overridden, field)) return null;
    if (view?.overridePending) return OVERRIDE_PENDING_NOTE;
    if (view?.overrideError) return OVERRIDE_UNKNOWN_NOTE;
    return OVERRIDDEN_NOTE;
  }

  function requestClose() {
    if (dirty && !saving) {
      confirmDiscard = true;
      return;
    }
    onClose();
  }

  async function save(allowDropComments: boolean) {
    if (!values || Object.keys(errors).length > 0 || saving) return;
    if (!dirty) {
      onClose();
      return;
    }
    saving = true;
    saveError = null;
    try {
      const outcome = await invoke<SaveOutcome>('save_settings', { patch: { changes }, allowDropComments });
      if (outcome.status === 'needs_comment_confirmation') {
        confirmComments = true;
        return;
      }
      confirmComments = false;
      onSaved?.(changes.map((change) => change.key));
      onClose();
    } catch (e) {
      saveError = String(e);
    } finally {
      saving = false;
    }
  }

  async function testCommand() {
    if (!values || testing) return;
    const command = values.overrideCommand.trim();
    if (command === '') return;
    testing = true;
    testResult = null;
    try {
      const count = await invoke<number>('test_config_override_command', { command });
      testResult = { ok: true, text: `The command works. It overrides ${count} value${count === 1 ? '' : 's'}.` };
    } catch (e) {
      testResult = { ok: false, text: String(e) };
    } finally {
      testing = false;
    }
  }

  async function copy(text: string, what: string) {
    try {
      await navigator.clipboard.writeText(text);
      notice = `Copied ${what}`;
    } catch (e) {
      notice = `Could not copy: ${e}`;
    }
  }

  async function run(command: string) {
    try {
      await invoke(command);
    } catch (e) {
      notice = String(e);
    }
  }

  /// Cycle Tab / Shift+Tab within the screen
  function trapTab(e: KeyboardEvent) {
    if (e.key !== 'Tab' || !dialog) return;
    const focusable = Array.from(
      dialog.querySelectorAll<HTMLElement>('button:not(:disabled), input:not(:disabled), select:not(:disabled), textarea:not(:disabled)'),
    );
    if (focusable.length === 0) return;
    const first = focusable[0];
    const last = focusable[focusable.length - 1];
    const active = document.activeElement;
    if (e.shiftKey && (active === first || !dialog.contains(active))) {
      e.preventDefault();
      last.focus();
    } else if (!e.shiftKey && (active === last || !dialog.contains(active))) {
      e.preventDefault();
      first.focus();
    }
  }

  const input =
    'w-full rounded border border-[#3a3a3a] bg-[#141414] px-2 py-1 font-mono text-xs text-[#e5e5e5] disabled:cursor-not-allowed disabled:opacity-50';
  const small =
    'shrink-0 whitespace-nowrap rounded border border-[#4a4a4a] px-2 py-0.5 text-[11px] text-[#d4d4d4] hover:bg-[#2a2a2a] disabled:opacity-40';
  const muted = 'text-[#8a8a8a]';
  const heading = 'text-[13px] font-semibold text-[#e0b36a]';
</script>

<svelte:window
  onkeydown={(e) => {
    if (suspended) return;
    trapTab(e);
    if (e.key === 'Escape') {
      e.preventDefault();
      if (confirmComments) confirmComments = false;
      else if (confirmDiscard) confirmDiscard = false;
      else requestClose();
    }
  }}
/>

{#snippet notes(field: string)}
  {#if noteFor(field)}
    <p class="text-[11px] text-[#e3b341]" data-annotate={`text-overridden-${field}`}>{noteFor(field)}</p>
  {/if}
  {#if errors[field]}
    <p class="text-[11px] text-[#f87171]" data-annotate={`text-error-${field}`}>{errors[field]}</p>
  {/if}
{/snippet}

{#snippet toggleSelect(field: string, value: Toggle, onchange: (v: Toggle) => void, defaultLabel: string)}
  <select
    class={`${input} max-w-48`}
    data-annotate={`select-${field}`}
    disabled={locked(field)}
    {value}
    onchange={(e) => onchange(e.currentTarget.value as Toggle)}
  >
    <option value="">{defaultLabel}</option>
    <option value="true">On</option>
    <option value="false">Off</option>
  </select>
{/snippet}

<div
  class="fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4"
  role="presentation"
  data-modal
  data-annotate="backdrop-settings"
  onclick={(e) => {
    if (e.target === e.currentTarget) requestClose();
  }}
>
  <div
    class="flex max-h-full w-full max-w-2xl flex-col overflow-hidden rounded-lg border border-[#3a3a3a] bg-[#1c1c1c] text-[#d4d4d4] shadow-xl outline-none"
    role="dialog"
    aria-modal="true"
    aria-labelledby="settings-title"
    tabindex="-1"
    bind:this={dialog}
  >
    <div class="flex items-center justify-between gap-2 border-b border-[#2e2e2e] px-4 py-3">
      <div id="settings-title" class="text-sm font-semibold">Settings</div>
      <div class="flex gap-2">
        <button class={small} data-annotate="button-settings-open-file" title="Open config.yaml in your text editor (keeps your comments)" onclick={() => run('open_config_file')}>
          Open config file
        </button>
        <button class={small} data-annotate="button-settings-reveal" title="Show config.yaml in Finder" onclick={() => run('reveal_config_file')}>
          Show in Finder
        </button>
      </div>
    </div>

    <!-- No input while saving or while "Load" is loading (input while saving does not go into the save, and loading rebuilds the form from the response) -->
    <fieldset class="flex min-w-0 flex-col gap-5 overflow-auto px-4 py-3 text-xs" disabled={saving || loadingOverride}>
      {#if loadError}
        <p class="whitespace-pre-wrap font-mono text-[#f87171]">{loadError}</p>
      {:else if !view || !values}
        <p class={muted}>Loading...</p>
      {:else}
        <div class={`flex flex-col gap-1 ${muted}`}>
          <p>Saved to <span class="font-mono text-[#bdbdbd]">{view.configPath}</span>. Changes apply to new tabs; some need a restart.</p>
          {#if view.readonlyReason}
            <p class="text-[#e3b341]" data-annotate="text-settings-readonly">Read-only: {view.readonlyReason}</p>
          {/if}
          {#if view.overridePending || view.overrideError}
            <div class="flex items-center gap-2 text-[#e3b341]" data-annotate="text-override-pending">
              <span class="flex-1">
                {view.overridePending
                  ? 'config_override_command has not been loaded yet, so the values it may provide are locked.'
                  : 'config_override_command could not be loaded (see below), so the values it may provide are locked.'}
                You can still change the command itself.
              </span>
              <button
                type="button"
                class={small}
                data-annotate="button-load-override"
                disabled={loadingOverride || dirty}
                title={dirty ? 'Save or discard your changes first' : 'Run the command now (1Password may ask you to unlock)'}
                onclick={async () => {
                  loadingOverride = true;
                  await load(true);
                  loadingOverride = false;
                }}
              >
                {loadingOverride ? 'Loading...' : view.overridePending ? 'Load' : 'Retry'}
              </button>
            </div>
          {/if}
          {#if view.overrideError}
            <p class="whitespace-pre-wrap text-[#e3b341]">{view.overrideError}</p>
          {/if}
          {#if view.editable && view.hasComments}
            <p>config.yaml has comments. Saving here rewrites the file without them (you will be asked first). Use "Open config file" to keep them.</p>
          {/if}
        </div>

        <!-- General -->
        <section class="flex flex-col gap-2">
          <div role="heading" aria-level="3" class={heading}>General</div>
          <label class="flex flex-col gap-1">
            <span>Working directory for local chats <span class={muted}>(workingDirectory)</span></span>
            <input class={input} placeholder="~ (home)" data-annotate="input-working-directory" disabled={locked('workingDirectory')} value={values.workingDirectory} oninput={(e) => values && (values.workingDirectory = e.currentTarget.value)} />
          </label>
          {@render notes('workingDirectory')}
          <label class="flex flex-col gap-1">
            <span>Command to run in a new local shell tab <span class={muted}>(startupCommand)</span></span>
            <input class={input} placeholder="(none)" data-annotate="input-startup-command" disabled={locked('startupCommand')} value={values.startupCommand} oninput={(e) => values && (values.startupCommand = e.currentTarget.value)} />
          </label>
          {@render notes('startupCommand')}
          <div class="flex items-center justify-between gap-2">
            <span>Reopen the tabs from last time <span class={muted}>(restoreTabs)</span></span>
            {@render toggleSelect('restoreTabs', values.restoreTabs, (v) => values && (values.restoreTabs = v), 'Default (on)')}
          </div>
          {@render notes('restoreTabs')}
          <div class="flex flex-col gap-1">
            <label class="flex items-center gap-2">
              <input type="checkbox" data-annotate="checkbox-startup-tab" disabled={locked('startupTab')} checked={values.startupTabEnabled} onchange={(e) => values && (values.startupTabEnabled = e.currentTarget.checked)} />
              Choose the tab opened at startup <span class={muted}>(startupTab; default: a local Claude project tab)</span>
            </label>
            {#if values.startupTabEnabled}
              <div class="ml-5 flex gap-2">
                <select class={`${input} max-w-40`} data-annotate="select-startup-tab-target" disabled={locked('startupTab')} value={values.startupTabTarget} onchange={(e) => values && (values.startupTabTarget = e.currentTarget.value)}>
                  {#each [...new Set([...targetNames, values.startupTabTarget])] as name (name)}
                    <option value={name}>{name}</option>
                  {/each}
                </select>
                <select class={`${input} max-w-28`} data-annotate="select-startup-tab-mode" disabled={locked('startupTab')} value={values.startupTabMode} onchange={(e) => values && (values.startupTabMode = e.currentTarget.value as 'chat' | 'terminal')}>
                  <option value="chat">Chat</option>
                  <option value="terminal">Terminal</option>
                </select>
                <select class={`${input} max-w-28`} data-annotate="select-startup-tab-agent" disabled={locked('startupTab')} value={values.startupTabAgent} onchange={(e) => values && (values.startupTabAgent = e.currentTarget.value as typeof values.startupTabAgent)}>
                  {#each AGENTS as agent (agent)}
                    <option value={agent}>{AGENT_LABELS[agent]}</option>
                  {/each}
                </select>
                <label class="flex items-center gap-2" title={startupProjectUnavailable(values)}>
                  <input type="checkbox" data-annotate="checkbox-startup-tab-project" disabled={locked('startupTab') || startupProjectUnavailable(values) !== ''} checked={values.startupTabProject && startupProjectUnavailable(values) === ''} onchange={(e) => values && (values.startupTabProject = e.currentTarget.checked)} />
                  Project
                </label>
              </div>
            {/if}
          </div>
          {@render notes('startupTab')}
        </section>

        <!-- Notifications -->
        <section class="flex flex-col gap-2">
          <div role="heading" aria-level="3" class={heading}>Notifications</div>
          <span class={muted}>Shows an OS notification with the tab's name when something happens in a chat tab you are not looking at. The conversation is not shown. Applied when saved.</span>
          <div class="grid grid-cols-2 gap-2">
            <div class="flex flex-col gap-1">
              <span>Waiting for your answer <span class={muted}>(notifications.waiting)</span></span>
              {@render toggleSelect('notifications.waiting', values.notifyWaiting, (v) => values && (values.notifyWaiting = v), 'Default (on)')}
            </div>
            <div class="flex flex-col gap-1">
              <span>The reply ended <span class={muted}>(notifications.finished)</span></span>
              {@render toggleSelect('notifications.finished', values.notifyFinished, (v) => values && (values.notifyFinished = v), 'Default (on)')}
            </div>
          </div>
          {@render notes('notifications.waiting')}
          {@render notes('notifications.finished')}
        </section>

        <!-- Tab bar -->
        <section class="flex flex-col gap-2">
          <div role="heading" aria-level="3" class={heading}>Tab bar</div>
          <label class="flex flex-col gap-1">
            <span>Position <span class={muted}>(tabPosition)</span></span>
            <select class={`${input} max-w-80`} data-annotate="select-tab-position" disabled={locked('tabPosition')} value={values.tabPosition} onchange={(e) => values && (values.tabPosition = e.currentTarget.value)}>
              {#each TAB_POSITIONS as position (position.value)}<option value={position.value}>{position.label}</option>{/each}
            </select>
          </label>
          <span class={muted}>Applied when saved.</span>
          {@render notes('tabPosition')}
        </section>

        <!-- Projects -->
        <section class="flex flex-col gap-2">
          <div role="heading" aria-level="3" class={heading}>Projects</div>
          <label class="flex flex-col gap-1">
            <span>Folder for the records of project tabs <span class={muted}>(projects.dir)</span></span>
            <input class={input} placeholder="~/beckwell-projects" data-annotate="input-projects-dir" disabled={locked('projects.dir')} value={values.projectsDir} oninput={(e) => values && (values.projectsDir = e.currentTarget.value)} />
          </label>
          {@render notes('projects.dir')}
          <label class="flex flex-col gap-1">
            <span>Sub-agents working at the same time <span class={muted}>(projects.maxSubagents)</span></span>
            <input class={`${input} max-w-28`} placeholder="4" inputmode="numeric" data-annotate="input-projects-max-subagents" disabled={locked('projects.maxSubagents')} value={values.maxSubagents} oninput={(e) => values && (values.maxSubagents = e.currentTarget.value)} />
          </label>
          {@render notes('projects.maxSubagents')}
          <label class="flex flex-col gap-1">
            <span>Ask before a sub-agent starts <span class={muted}>(projects.confirmSubagents)</span></span>
            <select class={`${input} max-w-80`} data-annotate="select-projects-confirm" disabled={locked('projects.confirmSubagents')} value={values.confirmSubagents} onchange={(e) => values && (values.confirmSubagents = e.currentTarget.value)}>
              {#each CONFIRM_POLICIES as policy (policy.value)}<option value={policy.value}>{policy.label}</option>{/each}
            </select>
            <span class={muted}>With Never, text that tricks the main agent (a web page, for example) can have work done in any folder by an agent with your permission settings.</span>
          </label>
          {@render notes('projects.confirmSubagents')}
          <label class="flex flex-col gap-1">
            <span>Folder shared between your machines <span class={muted}>(projects.indexDir; empty: off)</span></span>
            <input class={input} placeholder="~/Library/Mobile Documents/com~apple~CloudDocs/beckwell-index" data-annotate="input-projects-index-dir" disabled={locked('projects.indexDir')} value={values.projectsIndexDir} oninput={(e) => values && (values.projectsIndexDir = e.currentTarget.value)} />
            <span class={muted}>The summary of every project is copied there, so that an agent on another machine can find it. In iCloud Drive this uploads the summaries.</span>
          </label>
          {@render notes('projects.indexDir')}
        </section>

        <!-- Panes -->
        <section class="flex flex-col gap-2">
          <div role="heading" aria-level="3" class={heading}>Panes</div>
          <span class={muted}>Splits the tab area of the window into panes when it is larger than these sizes (in points; the width includes the tool panes). Each pane shows a tab of the selected group.</span>
          <div class="grid grid-cols-2 gap-2">
            <label class="flex flex-col gap-1">
              <span>Add a column past these widths <span class={muted}>(panes.columnBreakpoints)</span></span>
              <input class={input} placeholder="Never split" spellcheck="false" data-annotate="input-pane-columns" disabled={locked('panes.columnBreakpoints')} value={values.paneColumns} oninput={(e) => values && (values.paneColumns = e.currentTarget.value)} />
            </label>
            <label class="flex flex-col gap-1">
              <span>Add a row past these heights <span class={muted}>(panes.rowBreakpoints)</span></span>
              <input class={input} placeholder="Never split" spellcheck="false" data-annotate="input-pane-rows" disabled={locked('panes.rowBreakpoints')} value={values.paneRows} oninput={(e) => values && (values.paneRows = e.currentTarget.value)} />
            </label>
          </div>
          <span class={muted}>Up to 3 ascending whole numbers, separated by commas. Empty never splits that way. Applied when saved.</span>
          {@render notes('panes.columnBreakpoints')}
          {@render notes('panes.rowBreakpoints')}
        </section>

        <!-- Tool panes -->
        <section class="flex flex-col gap-2">
          <div role="heading" aria-level="3" class={heading}>Tool panes</div>
          <span class={muted}>The panes around a chat open by themselves when the window is at least this wide (in points; 0: never). The buttons in the toolbar open and close them in any window. Applied when saved.</span>
          <div class="grid grid-cols-2 gap-2">
            {#each TOOL_PANE_FIELDS as { key, label } (key)}
              <div class="flex flex-col gap-1">
                <label class="flex flex-col gap-1">
                  <span>{label} <span class={muted}>(toolPanes.{key})</span></span>
                  <input class={input} inputmode="numeric" placeholder={String(DEFAULT_TOOL_PANE_WIDTHS[key])} spellcheck="false" data-annotate={`input-toolPanes-${key}`} disabled={locked(`toolPanes.${key}`)} value={values.toolPanes[key]} oninput={(e) => values && (values.toolPanes[key] = e.currentTarget.value)} />
                </label>
                {@render notes(`toolPanes.${key}`)}
              </div>
            {/each}
          </div>
        </section>

        <!-- Connections -->
        <section class="flex flex-col gap-2">
          <div class="flex items-center justify-between">
            <div role="heading" aria-level="3" class={heading}>Connections <span class={muted}>(targets)</span></div>
            <button
              type="button"
              class={small}
              data-annotate="button-add-target"
              disabled={locked('targets')}
              onclick={() => values && (values.targets = [...values.targets, emptyTarget()])}
            >
              Add connection
            </button>
          </div>
          <p class={muted}>SSH servers and Kubernetes deployments to open tabs on. This Mac ("local") is always available.</p>
          {@render notes('targets')}
          {#each values.targets as target, i (i)}
            <div class="flex flex-col gap-1.5 rounded border border-[#2e2e2e] p-2" data-annotate={`target-${i}`}>
              <div class="flex items-center gap-2">
                <input class={`${input} max-w-48`} placeholder="name" data-annotate={`input-target-name-${i}`} disabled={locked('targets')} value={target.name} oninput={(e) => (target.name = e.currentTarget.value)} />
                <select class={`${input} max-w-36`} data-annotate={`select-target-kind-${i}`} disabled={locked('targets')} value={target.kind} onchange={(e) => (target.kind = e.currentTarget.value as 'ssh' | 'kubernetes')}>
                  <option value="ssh">SSH</option>
                  <option value="kubernetes">Kubernetes</option>
                </select>
                <span class="flex-1"></span>
                <button
                  type="button"
                  class={small}
                  data-annotate={`button-remove-target-${i}`}
                  disabled={locked('targets')}
                  onclick={() => values && (values.targets = values.targets.filter((_, j) => j !== i))}
                >
                  Remove
                </button>
              </div>
              {#if target.kind === 'ssh'}
                <input class={input} placeholder="user@host (passed to ssh)" data-annotate={`input-target-ssh-${i}`} disabled={locked('targets')} value={target.ssh} oninput={(e) => (target.ssh = e.currentTarget.value)} />
              {:else}
                <div class="grid grid-cols-2 gap-1.5">
                  <input class={input} placeholder="deployment (required)" data-annotate={`input-target-deployment-${i}`} disabled={locked('targets')} value={target.deployment} oninput={(e) => (target.deployment = e.currentTarget.value)} />
                  <input class={input} placeholder="namespace" disabled={locked('targets')} value={target.namespace} oninput={(e) => (target.namespace = e.currentTarget.value)} />
                  <input class={input} placeholder="context" disabled={locked('targets')} value={target.context} oninput={(e) => (target.context = e.currentTarget.value)} />
                  <input class={input} placeholder="container" disabled={locked('targets')} value={target.container} oninput={(e) => (target.container = e.currentTarget.value)} />
                  <input class={`${input} col-span-2`} placeholder="kubeconfig (~/.kube/config)" disabled={locked('targets')} value={target.kubeconfig} oninput={(e) => (target.kubeconfig = e.currentTarget.value)} />
                </div>
              {/if}
              <input class={input} placeholder="working directory on the server (optional)" disabled={locked('targets')} value={target.workingDirectory} oninput={(e) => (target.workingDirectory = e.currentTarget.value)} />
              <input class={input} placeholder="avatar: image path or https URL (optional)" disabled={locked('targets')} value={target.avatar} oninput={(e) => (target.avatar = e.currentTarget.value)} />
              <div class="flex flex-wrap items-center gap-3">
                <span class={muted}>Agents:</span>
                {#each TARGET_AGENTS as agent (agent)}
                  <label class="flex items-center gap-1">
                    <input
                      type="checkbox"
                      disabled={locked('targets')}
                      checked={target.agents === null || target.agents.includes(agent)}
                      onchange={(e) => {
                        const current = target.agents ?? CHAT_AGENTS;
                        target.agents = e.currentTarget.checked ? [...current.filter((a) => a !== agent), agent] : current.filter((a) => a !== agent);
                      }}
                    />
                    {AGENT_LABELS[agent]}
                  </label>
                {/each}
              </div>
              <div class="flex flex-wrap items-center gap-3">
                <label class="flex items-center gap-1" title="Start Claude / Codex without permission prompts">
                  <input type="checkbox" disabled={locked('targets')} checked={target.skipPermissions} onchange={(e) => (target.skipPermissions = e.currentTarget.checked)} />
                  Skip permission prompts
                </label>
                {#if target.kind === 'ssh'}
                  <label class="flex items-center gap-1" title="ssh -A">
                    <input type="checkbox" disabled={locked('targets')} checked={target.forwardAgent} onchange={(e) => (target.forwardAgent = e.currentTarget.checked)} />
                    Forward the ssh agent
                  </label>
                {/if}
                {#if Object.keys(target.extra).length > 0}
                  <span class={muted}>Also set in config.yaml: {Object.keys(target.extra).join(', ')}</span>
                {/if}
              </div>
            </div>
          {/each}
        </section>

        <!-- Tab summaries -->
        <section class="flex flex-col gap-2">
          <div role="heading" aria-level="3" class={heading}>Tab names and summaries <span class={muted}>(tabSummary)</span></div>
          <p class={muted}>When on, the end of each changed tab is sent to the provider to name and summarize it. Off by default.</p>
          <div class="flex items-center justify-between gap-2">
            <span>Enabled</span>
            {@render toggleSelect('tabSummary.enabled', values.summaryEnabled, (v) => values && (values.summaryEnabled = v), 'Default (off)')}
          </div>
          {@render notes('tabSummary.enabled')}
          <div class="grid grid-cols-2 gap-2">
            <label class="flex flex-col gap-1">
              <span>Provider</span>
              <select class={input} data-annotate="select-summary-provider" disabled={locked('tabSummary.provider')} value={values.summaryProvider} onchange={(e) => values && (values.summaryProvider = e.currentTarget.value)}>
                {#each [...PROVIDERS, ...(PROVIDERS.some((p) => p.value === values?.summaryProvider) ? [] : [{ value: values.summaryProvider, label: values.summaryProvider }])] as p (p.value)}
                  <option value={p.value}>{p.label}</option>
                {/each}
              </select>
            </label>
            <label class="flex flex-col gap-1">
              <span>Show the summary in</span>
              <select class={input} data-annotate="select-summary-display" disabled={locked('tabSummary.display')} value={values.summaryDisplay} onchange={(e) => values && (values.summaryDisplay = e.currentTarget.value)}>
                {#each DISPLAYS as d (d.value)}
                  <option value={d.value}>{d.label}</option>
                {/each}
              </select>
            </label>
            <label class="flex flex-col gap-1">
              <span>Model <span class={muted}>(empty = provider default)</span></span>
              <input class={input} data-annotate="input-summary-model" disabled={locked('tabSummary.model')} value={values.summaryModel} oninput={(e) => values && (values.summaryModel = e.currentTarget.value)} />
            </label>
            <label class="flex flex-col gap-1">
              <span>Interval seconds <span class={muted}>(default 120, min 15)</span></span>
              <input class={input} inputmode="numeric" placeholder="120" data-annotate="input-summary-interval" disabled={locked('tabSummary.intervalSeconds')} value={values.summaryInterval} oninput={(e) => values && (values.summaryInterval = e.currentTarget.value)} />
            </label>
            <label class="col-span-2 flex flex-col gap-1">
              <span>CLI command <span class={muted}>(for CLI providers; empty = claude / codex / fm)</span></span>
              <input class={input} data-annotate="input-summary-command" disabled={locked('tabSummary.command')} value={values.summaryCommand} oninput={(e) => values && (values.summaryCommand = e.currentTarget.value)} />
            </label>
          </div>
          {@render notes('tabSummary.provider')}
          {@render notes('tabSummary.intervalSeconds')}

          <span>API key <span class={muted}>(OpenAI / Anthropic providers; empty = the environment variable)</span></span>
          {#if isOverridden(overridden, 'tabSummary.apiKey')}
            {@render notes('tabSummary.apiKey')}
          {:else}
            <div class="flex flex-col gap-1.5 rounded border border-[#2e2e2e] p-2">
              <label class="flex items-center gap-2">
                <input type="radio" name="api-key-mode" data-annotate="radio-api-key-op" disabled={locked('tabSummary.apiKey')} checked={values.apiKeyMode === 'op'} onchange={() => values && (values.apiKeyMode = 'op')} />
                Get it from 1Password (recommended) — see below
              </label>
              <label class="flex items-center gap-2">
                <input type="radio" name="api-key-mode" data-annotate="radio-api-key-direct" disabled={locked('tabSummary.apiKey')} checked={values.apiKeyMode === 'direct'} onchange={() => values && (values.apiKeyMode = 'direct')} />
                Enter it here (stored as plain text in config.yaml)
              </label>
              {#if values.apiKeyMode === 'direct'}
                <input
                  class={`${input.replace('w-full ', '')} ml-5 w-[calc(100%-1.25rem)]`}
                  type="password"
                  autocomplete="off"
                  placeholder={apiKeySet ? 'A key is stored. Type a new one to replace it' : 'Paste the key'}
                  data-annotate="input-summary-api-key"
                  disabled={locked('tabSummary.apiKey') || values.removeApiKey}
                  value={values.apiKeyInput}
                  oninput={(e) => values && (values.apiKeyInput = e.currentTarget.value)}
                />
              {/if}
              {#if apiKeySet}
                <label class={`ml-5 flex items-center gap-2 ${muted}`}>
                  <input type="checkbox" data-annotate="checkbox-remove-api-key" disabled={locked('tabSummary.apiKey')} checked={values.removeApiKey} onchange={(e) => values && (values.removeApiKey = e.currentTarget.checked)} />
                  Remove the key stored in config.yaml when saving
                </label>
              {/if}
              {@render notes('tabSummary.apiKey')}
            </div>
          {/if}
        </section>

        <!-- 1Password -->
        <section class="flex flex-col gap-1.5">
          <div role="heading" aria-level="3" class={heading}>Keep secrets in 1Password (config_override_command)</div>
          <p class={muted}>
            A command whose output (YAML) is merged over config.yaml, so secrets stay in 1Password. It runs without a shell (no pipes,
            redirects or variables) and is cached until config.yaml changes.
          </p>
          <p class={muted}>1. In 1Password, save this YAML in a field (with your real key):</p>
          <div class="flex items-start gap-2">
            <div class="flex-1 whitespace-pre rounded bg-[#141414] px-2 py-1 font-mono text-[11px]">{OVERRIDE_YAML_TEMPLATE}</div>
            <button type="button" class={small} data-annotate="button-copy-override-yaml" onclick={() => copy(OVERRIDE_YAML_TEMPLATE, 'the YAML')}>Copy</button>
          </div>
          <p class={muted}>2. Enter a command that reads that field, then press Test:</p>
          <div class="flex items-center gap-2">
            <input
              class={input}
              placeholder={OP_COMMAND_EXAMPLE}
              data-annotate="input-override-command"
              disabled={locked('config_override_command')}
              value={values.overrideCommand}
              oninput={(e) => {
                if (values) {
                  values.overrideCommand = e.currentTarget.value;
                  values.clearOverrideCommand = false;
                }
                testResult = null;
              }}
            />
            <button
              type="button"
              class={small}
              data-annotate="button-use-op-command"
              title="Put the example into the field (replace the placeholders)"
              disabled={locked('config_override_command') || values.overrideCommand.trim() !== ''}
              onclick={() => values && (values.overrideCommand = OP_COMMAND_EXAMPLE)}
            >
              Use example
            </button>
            <button
              type="button"
              class={small}
              data-annotate="button-test-override-command"
              title="Run the command now and count the values it overrides (values are not shown)"
              disabled={testing || values.overrideCommand.trim() === '' || !!errors['config_override_command']}
              onclick={testCommand}
            >
              {testing ? 'Testing...' : 'Test'}
            </button>
            <button
              type="button"
              class={small}
              data-annotate="button-reset-config_override_command"
              title="Remove the command from config.yaml"
              disabled={locked('config_override_command') ||
                (values.overrideCommand === '' && (!values.overrideCommandPresent || values.clearOverrideCommand))}
              onclick={() => {
                if (!values) return;
                values.overrideCommand = '';
                values.clearOverrideCommand = true;
                testResult = null;
              }}
            >
              Reset
            </button>
          </div>
          {#if testResult}
            <p class={`whitespace-pre-wrap text-[11px] ${testResult.ok ? 'text-[#4ade80]' : 'text-[#f87171]'}`} data-annotate="text-test-override-result">
              {testResult.text}
            </p>
          {/if}
          {@render notes('config_override_command')}
        </section>
      {/if}

      {#if saveError}
        <p class="whitespace-pre-wrap font-mono text-[#f87171]" data-annotate="text-settings-save-error">{saveError}</p>
      {/if}
      {#if notice}
        <p class={muted} data-annotate="text-settings-notice">{notice}</p>
      {/if}
    </fieldset>

    <div class="flex flex-col gap-2 border-t border-[#2e2e2e] px-4 py-3 text-xs">
      {#if confirmComments && view}
        <div class="flex flex-col gap-2 rounded border border-[#a16207] bg-[#2a2410] p-2">
          <p class="text-[#fcd34d]">
            config.yaml has comments. Saving from this window rewrites the file and removes them.
            {view.backupExists ? 'The copy made before the first save is at' : 'A copy of the current file is kept at'}
            <span class="font-mono">{view.backupPath}</span>.
          </p>
          <div class="flex justify-end gap-2">
            <button class="rounded border border-[#4a4a4a] px-3 py-1" data-annotate="button-comments-cancel" onclick={() => (confirmComments = false)}>Cancel</button>
            <button class="rounded bg-[#b45309] px-3 py-1 text-white hover:bg-[#d97706]" data-annotate="button-comments-save-anyway" disabled={saving} onclick={() => save(true)}>
              Save and remove comments
            </button>
          </div>
        </div>
      {:else if confirmDiscard}
        <div class="flex items-center justify-end gap-2">
          <span class="mr-auto text-[#e3b341]">Discard your changes?</span>
          <button class="rounded border border-[#4a4a4a] px-3 py-1" data-annotate="button-settings-keep-editing" onclick={() => (confirmDiscard = false)}>Keep editing</button>
          <button class="rounded bg-[#b91c1c] px-3 py-1 text-white hover:bg-[#dc2626]" data-annotate="button-settings-discard" onclick={onClose}>Discard</button>
        </div>
      {:else}
        <div class="flex justify-end gap-2">
          <button class="rounded border border-[#4a4a4a] px-3 py-1" data-annotate="button-settings-close" onclick={requestClose}>{dirty ? 'Cancel' : 'Close'}</button>
          <button
            class="rounded bg-[#2563eb] px-3 py-1 text-white hover:bg-[#3b82f6] disabled:opacity-40"
            data-annotate="button-settings-save"
            disabled={!view?.editable || !dirty || saving || Object.keys(errors).length > 0}
            onclick={() => save(false)}
          >
            {saving ? 'Saving...' : 'Save'}
          </button>
        </div>
      {/if}
    </div>
  </div>
</div>
