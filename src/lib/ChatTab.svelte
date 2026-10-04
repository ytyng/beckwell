<script lang="ts">
  import { onMount, onDestroy, tick } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import { listen, type UnlistenFn } from '@tauri-apps/api/event';
  import { LOCAL_TARGET } from '$lib/tab-spec';

  type Props = {
    active: boolean;
    // 接続先の名前 (config.yaml の targets、またはローカル)
    target: string;
    // claude_reset が返した世代。claude_start に添え、再読み込み前のページが送った起動要求と区別させる
    generation: number;
    // プロセス ID はページ全体で採番する (タブをまたいで重複させず、再利用もしない)
    allocateProcessId: () => number;
    onTitleChange: (title: string) => void;
  };
  let { active, target, generation, allocateProcessId, onTitleChange }: Props = $props();
  const remote = target !== LOCAL_TARGET;

  // 画面に並べる項目。Claude Code の stream-json イベントをこの形に正規化する
  type Item =
    | { kind: 'user'; text: string }
    | { kind: 'text'; text: string; streaming: boolean }
    | { kind: 'thinking'; text: string; streaming: boolean }
    | { kind: 'tool_use'; toolUseId: string; name: string; input: Record<string, unknown>; result: string | null; isError: boolean }
    | { kind: 'permission'; requestId: string; toolName: string; description: string; input: Record<string, unknown>; decision: 'allow' | 'deny' | null }
    | { kind: 'result'; subtype: string; costUsd: number; durationMs: number; numTurns: number }
    | { kind: 'note'; text: string; level: 'info' | 'error' };

  type SessionInfo = { sessionId: string; model: string; cwd: string; tools: number };

  let items = $state<Item[]>([]);
  // ACE の内容。Send ボタンの活性判定用に change イベントで同期する
  let input = $state('');
  let cwdInput = $state('');
  let model = $state('');
  let busy = $state(false);
  let running = $state(false);
  // claude_stop / claude_start の往復中。この間の再実行は、止める人のいないプロセスを作るので弾く
  let starting = $state(false);
  let session = $state<SessionInfo | null>(null);
  let usage = $state<{ fiveHour: number; sevenDay: number } | null>(null);
  let logElement: HTMLDivElement;
  let editorElement: HTMLDivElement;
  let editor: any;

  // 現在のプロセスの ID。再起動のたびに採番し直し、古いプロセスの残りイベントを捨てる
  let processId = 0;
  // タブが閉じられた後に claude_start の応答が届いた時、そのプロセスを止めるための印
  let destroyed = false;
  // claude_start の応答より先に claude_exit が届いた時に、running を true に戻さないための記録
  let exitedId = 0;
  const unlisteners: UnlistenFn[] = [];

  function push(item: Item) {
    items.push(item);
    scrollToBottom();
  }

  function note(text: string, level: 'info' | 'error' = 'info') {
    push({ kind: 'note', text, level });
  }

  async function scrollToBottom() {
    await tick();
    logElement?.scrollTo({ top: logElement.scrollHeight });
  }

  function setTitle(cwd: string | null) {
    const directory = cwd ? cwd.replace(/\/+$/, '').split('/').pop() || cwd : '';
    if (remote) onTitleChange(directory ? `${target}: ${directory}` : target);
    else if (directory) onTitleChange(directory);
  }

  async function startSession() {
    if (starting) return;
    starting = true;
    try {
      if (running) {
        await invoke('claude_stop', { id: processId });
        running = false;
      }
      if (destroyed) return;
      processId = allocateProcessId();
      const id = processId;
      items = [];
      session = null;
      busy = false;

      const started = await invoke<{ cwd: string | null }>('claude_start', {
        id,
        generation,
        target,
        cwd: cwdInput || null,
        model: model || null,
      });
      if (destroyed) {
        await invoke('claude_stop', { id });
        return;
      }
      // リモートで作業ディレクトリの指定が無い時は null。cwd 欄は空のままにして、Restart でも指定無しで起動させる
      cwdInput = started.cwd ?? '';
      setTitle(started.cwd);
      const where = started.cwd ? ` in ${started.cwd}` : '';
      // リモートでは、この時点で起動できているのは手元の ssh / kubectl まで (接続の失敗はこの後に届く)
      note(remote ? `connecting to ${target}: claude${where}` : `claude started${where}`);
      if (exitedId !== id) {
        running = true;
        if (active) editor?.focus();
      }
    } catch (e) {
      note(String(e), 'error');
    } finally {
      starting = false;
    }
  }

  async function write(payload: unknown): Promise<boolean> {
    try {
      await invoke('claude_write', { id: processId, line: JSON.stringify(payload) });
      return true;
    } catch (e) {
      note(String(e), 'error');
      return false;
    }
  }

  async function send() {
    const text = (editor?.getValue() ?? '').trim();
    if (!text || !running || busy) return;
    editor.setValue('', -1);
    busy = true;
    push({ kind: 'user', text });
    const id = processId;
    const written = await write({ type: 'user', message: { role: 'user', content: text } });
    // 届かなかったメッセージには result が返らないので、ここで戻さないと以後送信できなくなる
    if (!written && id === processId) busy = false;
  }

  async function respondPermission(item: Extract<Item, { kind: 'permission' }>, decision: 'allow' | 'deny') {
    if (item.decision) return;
    item.decision = decision;
    const response =
      decision === 'allow'
        ? { behavior: 'allow', updatedInput: item.input }
        : { behavior: 'deny', message: 'The user denied this tool call.' };
    const written = await write({
      type: 'control_response',
      response: { subtype: 'success', request_id: item.requestId, response },
    });
    // 応答が届かないと Claude Code は待ち続けるので、もう一度押せるように戻す
    if (!written) item.decision = null;
  }

  // 現在のターンのストリーミング中の項目。差分は最後のブロックに足し、
  // 最終的な assistant メッセージは最初の未確定ブロックから順に確定させる
  function streamingItem(kind: 'text' | 'thinking', which: 'first' | 'last') {
    let found = null;
    for (let i = items.length - 1; i >= 0; i--) {
      const item = items[i];
      if (item.kind === 'user') break;
      if (item.kind === kind && item.streaming) {
        found = item;
        if (which === 'last') break;
      }
    }
    return found;
  }

  function handleStreamEvent(event: any) {
    if (event.type === 'content_block_start') {
      const type = event.content_block?.type;
      if (type === 'text' || type === 'thinking') {
        push({ kind: type, text: '', streaming: true });
      }
    } else if (event.type === 'content_block_delta') {
      const delta = event.delta;
      if (delta?.type === 'text_delta') {
        const target = streamingItem('text', 'last');
        if (target) target.text += delta.text;
        else push({ kind: 'text', text: delta.text, streaming: true });
        scrollToBottom();
      } else if (delta?.type === 'thinking_delta') {
        const target = streamingItem('thinking', 'last');
        if (target) target.text += delta.thinking;
      }
    }
  }

  function handleAssistant(message: any) {
    for (const block of message.content ?? []) {
      if (block.type === 'text' || block.type === 'thinking') {
        const text = block.type === 'text' ? block.text : block.thinking;
        const target = streamingItem(block.type, 'first');
        if (target) {
          target.text = text;
          target.streaming = false;
        } else if (text) {
          push({ kind: block.type, text, streaming: false });
        }
      } else if (block.type === 'tool_use') {
        push({
          kind: 'tool_use',
          toolUseId: block.id,
          name: block.name,
          input: block.input ?? {},
          result: null,
          isError: false,
        });
      }
    }
  }

  function handleUser(message: any) {
    const content = message.content;
    if (!Array.isArray(content)) return;
    for (const block of content) {
      if (block.type !== 'tool_result') continue;
      const target = items.find((i) => i.kind === 'tool_use' && i.toolUseId === block.tool_use_id);
      if (target && target.kind === 'tool_use') {
        target.result = stringifyToolResult(block.content);
        target.isError = Boolean(block.is_error);
      }
    }
  }

  function stringifyToolResult(content: unknown): string {
    if (typeof content === 'string') return content;
    if (Array.isArray(content)) {
      return content
        .map((c) => (c?.type === 'text' ? c.text : `[${c?.type ?? 'unknown'}]`))
        .join('\n');
    }
    return JSON.stringify(content, null, 2);
  }

  function handleControlRequest(event: any) {
    const request = event.request;
    if (request?.subtype === 'can_use_tool') {
      push({
        kind: 'permission',
        requestId: event.request_id,
        toolName: request.tool_name,
        description: request.description ?? '',
        input: request.input ?? {},
        decision: null,
      });
      return;
    }
    // 未対応のリクエストは応答しないと Claude Code が待ち続けるので、エラーで返す
    write({
      type: 'control_response',
      response: { subtype: 'error', request_id: event.request_id, error: `Unsupported request: ${request?.subtype}` },
    });
    note(`Unsupported control_request: ${request?.subtype}`, 'error');
  }

  function handleEvent(event: any) {
    switch (event.type) {
      case 'system':
        if (event.subtype === 'init') {
          session = {
            sessionId: event.session_id,
            model: event.model ?? '',
            cwd: event.cwd ?? '',
            tools: event.tools?.length ?? 0,
          };
          // リモートで指定無しの時は、ここで初めて実際のディレクトリが分かる
          if (event.cwd) setTitle(event.cwd);
        }
        break;
      case 'stream_event':
        handleStreamEvent(event.event);
        break;
      case 'assistant':
        handleAssistant(event.message);
        break;
      case 'user':
        handleUser(event.message);
        break;
      case 'control_request':
        handleControlRequest(event);
        break;
      case 'rate_limit_event': {
        const windows = event.rate_limit_info?.unifiedWindows;
        if (windows) {
          usage = {
            fiveHour: windows.five_hour?.utilization ?? 0,
            sevenDay: windows.seven_day?.utilization ?? 0,
          };
        }
        break;
      }
      case 'result':
        busy = false;
        push({
          kind: 'result',
          subtype: event.subtype,
          costUsd: event.total_cost_usd ?? 0,
          durationMs: event.duration_ms ?? event.duration_api_ms ?? 0,
          numTurns: event.num_turns ?? 0,
        });
        if (event.is_error) {
          note(stringifyToolResult(event.result ?? event.errors ?? 'error'), 'error');
        }
        break;
    }
  }

  async function setupEditor() {
    const ace = await import('ace-builds');
    await import('ace-builds/src-noconflict/mode-markdown');
    await import('ace-builds/src-noconflict/theme-monokai');
    await import('ace-builds/src-noconflict/keybinding-vscode');

    // import を待つ間にタブが閉じられていたら、破棄する人のいないエディタを作らない
    if (destroyed) return;
    editor = ace.edit(editorElement);
    editor.setReadOnly(!running);
    editor.setTheme('ace/theme/monokai');
    editor.session.setMode('ace/mode/markdown');
    editor.setKeyboardHandler('ace/keyboard/vscode');
    editor.session.setUseWrapMode(true);
    editor.setOptions({ fontSize: '14px', showPrintMargin: false });
    editor.session.on('change', () => {
      input = editor.getValue();
    });

    editor.commands.addCommand({
      name: 'sendInput',
      bindKey: { win: 'Ctrl-Enter', mac: 'Command-Enter' },
      exec: send,
    });
    // ACE のコマンドに届かないことがあるので、DOM 側でも拾う (メインページと同じ)
    editorElement.addEventListener(
      'keydown',
      (event) => {
        if (event.key === 'Enter' && (event.metaKey || event.ctrlKey) && !event.shiftKey && !event.altKey) {
          event.preventDefault();
          event.stopPropagation();
          send();
        }
      },
      true,
    );
  }

  $effect(() => {
    // editor は $state ではないので、running を先に読んで依存に登録する
    // (editor?.setReadOnly(!running) だと、editor が無い間は running が読まれず、以後再実行されない)
    const readOnly = !running;
    editor?.setReadOnly(readOnly);
  });

  $effect(() => {
    if (active) editor?.focus();
  });

  // ウィンドウにドロップされたファイルのパスなどを入力欄の末尾に足す
  export function insertText(text: string) {
    if (!editor) return;
    const current = editor.getValue();
    editor.setValue(current.trim() ? `${current} ${text}` : text, -1);
    editor.navigateFileEnd();
    editor.focus();
  }

  function summarizeInput(name: string, input: Record<string, unknown>): string {
    if (typeof input.command === 'string') return input.command;
    if (typeof input.file_path === 'string') return input.file_path;
    if (typeof input.pattern === 'string') return input.pattern;
    if (typeof input.description === 'string') return input.description;
    const json = JSON.stringify(input);
    return json.length > 120 ? json.slice(0, 120) + '…' : json;
  }

  onMount(async () => {
    await setupEditor();
    if (destroyed) {
      editor?.destroy();
      return;
    }

    unlisteners.push(
      await listen<{ id: number; line: string }>('claude_event', (event) => {
        if (event.payload.id !== processId) return;
        try {
          handleEvent(JSON.parse(event.payload.line));
        } catch (e) {
          note(`Unparseable line: ${event.payload.line.slice(0, 200)}`, 'error');
        }
      }),
      await listen<{ id: number; line: string }>('claude_stderr', (event) => {
        if (event.payload.id !== processId) return;
        note(event.payload.line, 'error');
      }),
      await listen<{ id: number; code: number | null }>('claude_exit', (event) => {
        if (event.payload.id !== processId) return;
        exitedId = event.payload.id;
        running = false;
        busy = false;
        note(`claude exited (code ${event.payload.code ?? 'unknown'})`, event.payload.code === 0 ? 'info' : 'error');
      }),
    );

    if (destroyed) {
      unlisteners.forEach((unlisten) => unlisten());
      return;
    }

    // listen の登録後に起動する (起動直後のプロセスの出力を取りこぼさない順)
    await startSession();
  });

  onDestroy(() => {
    destroyed = true;
    editor?.destroy();
    unlisteners.forEach((unlisten) => unlisten());
    // 起動の応答待ちの間はまだ登録されていないことがあるので、その場合は startSession が応答後に止める
    if (processId) invoke('claude_stop', { id: processId });
  });
</script>

<div
  class="absolute inset-0 z-10 flex flex-col bg-[#231003] text-[#d4d4d4] text-sm"
  style:visibility={active ? 'visible' : 'hidden'}
>
  <header class="flex items-center gap-2 px-3 h-10 shrink-0 bg-[#141414] border-b border-[#333] text-xs">
    <label class="flex items-center gap-1 min-w-0 flex-1">
      {#if remote}
        <span class="shrink-0 px-1.5 py-0.5 rounded bg-[#5a3d14] text-[#eee]">{target}</span>
      {/if}
      <span class="text-[#888]">cwd</span>
      <input
        class="flex-1 min-w-0 bg-[#1e1e1e] border border-[#333] rounded px-2 py-1 text-[#ddd] focus:outline-none focus:border-[#666]"
        bind:value={cwdInput}
        placeholder={remote ? `directory on ${target}` : '~/workspace/...'}
        onkeydown={(e) => e.key === 'Enter' && startSession()}
      />
    </label>
    <select class="bg-[#1e1e1e] border border-[#333] rounded px-2 py-1 text-[#ddd]" bind:value={model}>
      <option value="">default model</option>
      <option value="opus">opus</option>
      <option value="sonnet">sonnet</option>
      <option value="haiku">haiku</option>
    </select>
    <button
      type="button"
      class="px-3 py-1 rounded bg-[#333] hover:bg-[#444] text-[#eee] disabled:opacity-40"
      disabled={starting}
      onclick={startSession}
    >{running ? 'Restart' : 'Start'}</button>
    <span class="shrink-0 w-2 h-2 rounded-full {busy ? 'bg-amber-400 animate-pulse' : running ? 'bg-emerald-500' : 'bg-[#555]'}"></span>
  </header>

  {#if session || usage}
    <div class="flex gap-4 px-3 py-1 shrink-0 bg-[#1a1208] border-b border-[#333] text-[11px] text-[#999] font-mono truncate">
      {#if session}
        <span>session {session.sessionId.slice(0, 8)}</span>
        <span>{session.model}</span>
        <span>{session.tools} tools</span>
      {/if}
      {#if usage}
        <span class="ms-auto">5h {Math.round(usage.fiveHour * 100)}% · 7d {Math.round(usage.sevenDay * 100)}%</span>
      {/if}
    </div>
  {/if}

  <div class="flex-1 overflow-y-auto px-4 py-3 space-y-3" bind:this={logElement}>
    {#each items as item}
      {#if item.kind === 'user'}
        <div class="flex justify-end">
          <div class="max-w-[80%] rounded-lg px-3 py-2 bg-[#3a2a12] whitespace-pre-wrap break-words">{item.text}</div>
        </div>
      {:else if item.kind === 'text'}
        <div class="whitespace-pre-wrap break-words leading-relaxed {item.streaming ? 'opacity-80' : ''}">{item.text}</div>
      {:else if item.kind === 'thinking'}
        {#if item.text}
          <details class="text-[#8a8a8a] text-xs">
            <summary class="cursor-pointer select-none">thinking{item.streaming ? '…' : ''}</summary>
            <div class="mt-1 whitespace-pre-wrap break-words italic">{item.text}</div>
          </details>
        {/if}
      {:else if item.kind === 'tool_use'}
        <details class="rounded border border-[#3a3a3a] bg-[#1a1a1a] text-xs">
          <summary class="flex items-center gap-2 px-3 py-1.5 cursor-pointer select-none">
            <span class="font-semibold text-[#e0b36a]">{item.name}</span>
            <span class="truncate font-mono text-[#aaa]">{summarizeInput(item.name, item.input)}</span>
            <span class="ms-auto shrink-0 {item.result === null ? 'text-[#777]' : item.isError ? 'text-red-400' : 'text-emerald-400'}">
              {item.result === null ? 'running' : item.isError ? 'error' : 'done'}
            </span>
          </summary>
          <pre class="px-3 py-2 border-t border-[#333] overflow-x-auto text-[#bbb]">{JSON.stringify(item.input, null, 2)}</pre>
          {#if item.result !== null}
            <pre class="px-3 py-2 border-t border-[#333] overflow-x-auto max-h-64 {item.isError ? 'text-red-300' : 'text-[#9c9]'}">{item.result}</pre>
          {/if}
        </details>
      {:else if item.kind === 'permission'}
        <div class="rounded border px-3 py-2 text-xs {item.decision ? 'border-[#3a3a3a] bg-[#1a1a1a] text-[#888]' : 'border-amber-500 bg-[#2a1f0a]'}">
          <div class="flex items-center gap-2">
            <span class="font-semibold">Permission: {item.toolName}</span>
            <span class="truncate font-mono text-[#aaa]">{item.description || summarizeInput(item.toolName, item.input)}</span>
            {#if item.decision}
              <span class="ms-auto shrink-0 {item.decision === 'allow' ? 'text-emerald-400' : 'text-red-400'}">{item.decision === 'allow' ? 'allowed' : 'denied'}</span>
            {:else}
              <div class="ms-auto flex gap-2 shrink-0">
                <button type="button" class="px-3 py-1 rounded bg-emerald-700 hover:bg-emerald-600 text-white" onclick={() => respondPermission(item, 'allow')}>Allow</button>
                <button type="button" class="px-3 py-1 rounded bg-[#444] hover:bg-[#555] text-white" onclick={() => respondPermission(item, 'deny')}>Deny</button>
              </div>
            {/if}
          </div>
          <pre class="mt-2 overflow-x-auto max-h-48 text-[#bbb]">{JSON.stringify(item.input, null, 2)}</pre>
        </div>
      {:else if item.kind === 'result'}
        <div class="text-[11px] text-[#777] font-mono">
          {item.subtype} · {item.numTurns} turns · {(item.durationMs / 1000).toFixed(1)}s · ${item.costUsd.toFixed(4)}
        </div>
      {:else if item.kind === 'note'}
        <div class="text-xs font-mono {item.level === 'error' ? 'text-red-400' : 'text-[#777]'}">{item.text}</div>
      {/if}
    {/each}
  </div>

  <div class="flex shrink-0 border-t border-[#444]">
    <div class="flex-1 min-w-0 h-[100px]" bind:this={editorElement}></div>
    <button
      type="button"
      class="shrink-0 px-4 bg-[#5a3d14] hover:bg-[#6d4a19] text-white disabled:opacity-40"
      disabled={!running || busy || !input.trim()}
      onclick={send}
    >Send</button>
  </div>
</div>
