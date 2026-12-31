<script lang="ts">
  import { onMount } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import {
    AGENT_LABELS,
    CHAT_AGENTS,
    LOCAL_TARGET,
    SKIP_PERMISSIONS_AGENTS,
    MODE_LABELS,
    agentChoices,
    loadLastTabSpec,
    normalizeTabSpec,
    persistentAvailable,
    projectUnavailable,
    saveLastTabSpec,
    type Agent,
    type TabMode,
    type TabSpec,
    type TargetInfo,
  } from '$lib/tab-spec';

  type Props = {
    // The tab of the focused pane (it receives the keys)
    active: boolean;
    // Whether it is shown (while split, tabs other than the focused one are shown too). Defaults to active
    visible?: boolean;
    // The pane's position and size (CSS left / top / width / height). Defaults to filling the tab area
    rect?: string;
    onOpen: (spec: TabSpec) => void;
  };
  let { active, visible, rect, onOpen }: Props = $props();

  const MODES: TabMode[] = ['chat', 'terminal'];
  const ROWS = ['target', 'mode', 'agent', 'session'] as const;
  type Row = (typeof ROWS)[number];

  let targets = $state<TargetInfo[]>([{ name: LOCAL_TARGET, kind: 'local', agents: CHAT_AGENTS, skipPermissions: false }]);
  let configError = $state<string | null>(null);
  // Do not accept input until the target list has finished loading. The list being loaded only has local,
  // so even if the last choice was remote, pressing Enter right away would open it locally
  let loaded = $state(false);
  let spec = $state<TabSpec>(loadLastTabSpec());
  // The session kind asked for. Kept while another choice makes it unavailable, so that it comes back afterwards
  let session = $state<'project' | 'simple' | 'persistent'>('project');
  let focusedRow = $state<Row>('target');
  let root: HTMLDivElement;

  let currentTarget = $derived(targets.find((t) => t.name === spec.target));
  let agents = $derived(agentChoices(spec.mode, currentTarget));
  // On targets that skip permission prompts, show the Yolo mark on the buttons of the agents to launch
  let yolo = $derived(currentTarget?.skipPermissions ?? false);
  let canPersist = $derived(persistentAvailable(spec.mode, spec.agent, currentTarget));

  let noProject = $derived(projectUnavailable(spec.mode, spec.agent, currentTarget));

  function select(row: Row, value: string) {
    focusedRow = row;
    if (row === 'target') spec.target = value;
    else if (row === 'mode') spec.mode = value as TabMode;
    else if (row === 'agent') spec.agent = value as Agent;
    else session = value as typeof session;
    spec = normalizeTabSpec({ ...spec, persistent: session === 'persistent', project: session === 'project' }, targets);
  }

  function currentValue(row: Row): string {
    return row === 'session' ? (spec.persistent ? 'persistent' : spec.project ? 'project' : 'simple') : spec[row];
  }

  // The values selectable in that row (unselectable ones are skipped)
  function valuesOf(row: Row): string[] {
    if (row === 'target') return targets.map((t) => t.name);
    if (row === 'mode') return MODES;
    if (row === 'session') return [...(noProject ? [] : ['project']), 'simple', ...(canPersist ? ['persistent'] : [])];
    return agents.filter((c) => !c.disabled).map((c) => c.agent);
  }

  function move(row: Row, offset: number) {
    const values = valuesOf(row);
    const index = values.indexOf(currentValue(row));
    select(row, values[(index + offset + values.length) % values.length]);
  }

  function open() {
    if (!loaded) return;
    const normalized = normalizeTabSpec(spec, targets);
    saveLastTabSpec(normalized);
    onOpen(normalized);
  }

  function handleKeydown(event: KeyboardEvent) {
    if (!loaded || event.metaKey || event.ctrlKey || event.altKey) return;
    const rowIndex = ROWS.indexOf(focusedRow);
    switch (event.key) {
      case 'ArrowUp':
        focusedRow = ROWS[(rowIndex + ROWS.length - 1) % ROWS.length];
        break;
      case 'ArrowDown':
        focusedRow = ROWS[(rowIndex + 1) % ROWS.length];
        break;
      case 'ArrowLeft':
        move(focusedRow, -1);
        break;
      case 'ArrowRight':
        move(focusedRow, 1);
        break;
      case 'Enter':
        open();
        break;
      default:
        return;
    }
    event.preventDefault();
  }

  // While split, the Tab key can enter this screen and bring it to the front; leave the focus inside alone then
  $effect(() => {
    if (active && !root?.contains(document.activeElement)) root?.focus();
  });

  /** When the tab in the tab bar is pressed again while it is in front (active does not change, so the $effect above does not run) */
  export function focus() {
    root?.focus();
  }

  /** Whether node is part of this screen (while split, decides which pane an element that got the focus belongs to) */
  export function containsNode(node: Node): boolean {
    return root?.contains(node) ?? false;
  }

  onMount(async () => {
    // It is reloaded on every open, so after config.yaml is fixed the change takes effect without restarting the app
    try {
      const list = await invoke<{ targets: TargetInfo[]; error: string | null }>('get_targets');
      targets = list.targets;
      configError = list.error;
    } catch (e) {
      configError = String(e);
    }
    spec = normalizeTabSpec(spec, targets);
    loaded = true;
  });
</script>

{#snippet option(row: Row, value: string, label: string, disabled: boolean, hint: string, badge: string)}
  <button
    type="button"
    tabindex="-1"
    class="relative px-3 py-1.5 rounded border {currentValue(row) === value
      ? 'border-[#b8862f] bg-[#5a3d14] text-white'
      : 'border-[#333] bg-[#1e1e1e] text-[#bbb] hover:bg-[#2a2a2a]'} disabled:opacity-40 disabled:hover:bg-[#1e1e1e]"
    disabled={disabled || !loaded}
    title={hint}
    onclick={() => select(row, value)}
  >{label}{#if badge}<span
        class="absolute -top-2 -right-2 rounded-sm bg-[#c0392b] px-1 py-0.5 text-[10px] font-semibold leading-none text-white"
        title="Permission prompts are skipped on this target">{badge}</span>{/if}</button>
{/snippet}

<!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
<div
  class="absolute inset-0 z-10 flex overflow-auto bg-[#231003] text-[#d4d4d4] text-sm outline-none"
  style={rect}
  style:visibility={(visible ?? active) ? 'visible' : 'hidden'}
  tabindex="0"
  role="group"
  aria-label="New tab"
  bind:this={root}
  onkeydown={handleKeydown}
>
  <!-- Centered with m-auto (when the pane is small, the overflow can be scrolled into view; items-center would cut off the top) -->
  <div class="m-auto flex flex-col gap-4 w-[560px] max-w-full px-6 py-4">
    {#each ROWS as row}
      <div class="flex items-center gap-3">
        <div class="shrink-0 w-16 text-xs {focusedRow === row ? 'text-[#e0b36a]' : 'text-[#888]'}">
          {row === 'target' ? 'Target' : row === 'mode' ? 'Mode' : row === 'agent' ? 'Agent' : 'Session'}
        </div>
        <div class="flex flex-wrap gap-2">
          {#if row === 'target'}
            {#each targets as target (target.name)}
              {@render option('target', target.name, target.name, false, target.kind, '')}
            {/each}
          {:else if row === 'mode'}
            {#each MODES as mode}
              {@render option('mode', mode, MODE_LABELS[mode], false, '', '')}
            {/each}
          {:else if row === 'session'}
            {@render option(
              'session',
              'project',
              'Project',
              noProject !== '',
              noProject ||
                'Ask without choosing a folder. The agent keeps records of the work in the projects folder of the target and can search past ones. It cannot be Persistent as well: while disconnected, nobody would answer its tool calls',
              '',
            )}
            {@render option('session', 'simple', 'Simple-agent', false, 'The agent stops when the tab is closed or the connection drops', '')}
            {@render option(
              'session',
              'persistent',
              'Persistent',
              !canPersist,
              canPersist
                ? 'The agent keeps running on the target when the tab is closed or the connection drops. Reconnect to continue'
                : 'Chat with Claude on ssh targets only',
              '',
            )}
          {:else}
            {#each agents as choice (choice.agent)}
              {@render option(
                'agent',
                choice.agent,
                AGENT_LABELS[choice.agent],
                choice.disabled,
                choice.reason,
                yolo && !choice.disabled && SKIP_PERMISSIONS_AGENTS.includes(choice.agent) ? 'Yolo' : '',
              )}
            {/each}
          {/if}
        </div>
      </div>
    {/each}

    <div class="flex items-center gap-3 mt-2">
      <div class="shrink-0 w-16"></div>
      <button
        type="button"
        tabindex="-1"
        class="px-5 py-1.5 rounded bg-[#5a3d14] hover:bg-[#6d4a19] text-white disabled:opacity-40"
        disabled={!loaded}
        onclick={open}
      >Open <span class="ms-1 text-[#c9b48a]">⏎</span></button>
      <span class="text-xs text-[#777]">↑↓ row · ←→ choice</span>
    </div>

    {#if configError}
      <div class="text-xs font-mono text-red-400 whitespace-pre-wrap break-words">{configError}</div>
    {/if}
  </div>
</div>
