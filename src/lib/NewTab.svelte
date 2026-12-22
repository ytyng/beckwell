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
    saveLastTabSpec,
    type Agent,
    type TabMode,
    type TabSpec,
    type TargetInfo,
  } from '$lib/tab-spec';

  type Props = {
    // フォーカス中の区画のタブ (キー操作を受ける)
    active: boolean;
    // 見えているか (区画に分けている時は、前面でないタブも見える)。省略時は active
    visible?: boolean;
    // 区画の位置と大きさ (left / top / width / height の CSS)。省略時はタブの領域いっぱい
    rect?: string;
    onOpen: (spec: TabSpec) => void;
  };
  let { active, visible, rect, onOpen }: Props = $props();

  const MODES: TabMode[] = ['chat', 'terminal'];
  const ROWS = ['target', 'mode', 'agent', 'session'] as const;
  type Row = (typeof ROWS)[number];

  let targets = $state<TargetInfo[]>([{ name: LOCAL_TARGET, kind: 'local', agents: CHAT_AGENTS, skipPermissions: false }]);
  let configError = $state<string | null>(null);
  // 接続先の一覧を読み終えるまでは操作を受け付けない。読み込み中の一覧にはローカルしか無く、
  // 前回の選択がリモートでも、すぐ Enter を押すとローカルで開いてしまう
  let loaded = $state(false);
  let spec = $state<TabSpec>(loadLastTabSpec());
  let focusedRow = $state<Row>('target');
  let root: HTMLDivElement;

  let currentTarget = $derived(targets.find((t) => t.name === spec.target));
  let agents = $derived(agentChoices(spec.mode, currentTarget));
  // 権限確認を飛ばす接続先では、起動するエージェントのボタンに Yolo の印を出す
  let yolo = $derived(currentTarget?.skipPermissions ?? false);
  let canPersist = $derived(persistentAvailable(spec.mode, spec.agent, currentTarget));

  function select(row: Row, value: string) {
    focusedRow = row;
    if (row === 'target') spec.target = value;
    else if (row === 'mode') spec.mode = value as TabMode;
    else if (row === 'agent') spec.agent = value as Agent;
    else spec.persistent = value === 'persistent';
    spec = normalizeTabSpec(spec, targets);
  }

  function currentValue(row: Row): string {
    return row === 'session' ? (spec.persistent ? 'persistent' : 'normal') : spec[row];
  }

  // その行で選べる値 (選べないものは飛ばす)
  function valuesOf(row: Row): string[] {
    if (row === 'target') return targets.map((t) => t.name);
    if (row === 'mode') return MODES;
    if (row === 'session') return canPersist ? ['normal', 'persistent'] : ['normal'];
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

  // 区画に分けている時は、Tab キーでこの画面の中へ入って前面になることがある。その時は中のフォーカスを動かさない
  $effect(() => {
    if (active && !root?.contains(document.activeElement)) root?.focus();
  });

  /** 前面のまま、タブバーのタブを押し直した時 (active は変わらないので上の $effect は走らない) */
  export function focus() {
    root?.focus();
  }

  /** node がこの画面の中身か (区画に分けている時、フォーカスを受けた要素がどの区画のものかを決める) */
  export function containsNode(node: Node): boolean {
    return root?.contains(node) ?? false;
  }

  onMount(async () => {
    // 開くたびに読み直すので、config.yaml を直した後はアプリを再起動しなくても反映される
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
  <!-- m-auto で中央に置く (区画が小さい時は、はみ出した分をスクロールで見られる。items-center だと上が切れる) -->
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
            {@render option('session', 'normal', 'Normal', false, 'The agent stops when the tab is closed or the connection drops', '')}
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
