import { VisibleRenderers } from '$lib/visible-renderers';
import { attachWebgl } from '$lib/terminal-webgl';
import type { Agent } from '$lib/tab-spec';
import { invoke } from '@tauri-apps/api/core';
import { openUrl } from '@tauri-apps/plugin-opener';
import type { Terminal } from '@xterm/xterm';
import type { SearchAddon } from '@xterm/addon-search';
import { TERMINAL_FIND_HIGHLIGHT_LIMIT, TERMINAL_FIND_OPTIONS } from '$lib/terminal-find';

export const TERMINAL_BG_COLOR = '#231003';
const TERMINAL_FG_COLOR = '#d4d4d4';
// For terminals and the input area of a terminal tab. The same look as the text of the chat (14px): a monospace
// font looks larger. Also in .xterm of app.css
export const TERMINAL_FONT_SIZE = 13;
const FONT_FAMILY =
  '"RobotoMono Nerd Font Mono", "RobotoMono Nerd Font", "Roboto Mono", Consolas, "Courier New", monospace';

type XtermModules = {
  WebglAddon: typeof import('@xterm/addon-webgl').WebglAddon;
  Terminal: typeof import('@xterm/xterm').Terminal;
  Unicode11Addon: typeof import('@xterm/addon-unicode11').Unicode11Addon;
  WebLinksAddon: typeof import('@xterm/addon-web-links').WebLinksAddon;
  SearchAddon: typeof import('@xterm/addon-search').SearchAddon;
};

let xtermModulesPromise: Promise<XtermModules> | null = null;

async function loadXtermModules(): Promise<XtermModules> {
  xtermModulesPromise ??= (async () => {
    const [{ WebglAddon }, { Terminal }, { Unicode11Addon }, { WebLinksAddon }, { SearchAddon }] = await Promise.all([
      import('@xterm/addon-webgl'),
      import('@xterm/xterm'),
      import('@xterm/addon-unicode11'),
      import('@xterm/addon-web-links'),
      import('@xterm/addon-search'),
    ]);

    // Load the font explicitly
    await document.fonts.ready;
    await document.fonts.load(`${TERMINAL_FONT_SIZE}px "RobotoMono Nerd Font Mono"`);

    return { WebglAddon, Terminal, Unicode11Addon, WebLinksAddon, SearchAddon };
  })();
  return xtermModulesPromise;
}

// Open only while Cmd (Ctrl on Windows/Linux) is held, so that a stray click does not open it
function openLinkWithModifier(event: MouseEvent, uri: string) {
  if (!(event.metaKey || event.ctrlKey)) return;
  openUrl(uri).catch((e) => console.error('Failed to open link:', e));
}

export type FindResults = { resultIndex: number; resultCount: number };

export type TerminalSessionOptions = {
  onTitleChange: (title: string) => void;
  // Called when output has been drawn to the screen (used to schedule generating the tab name and summary; tab-summary.ts)
  onOutput?: () => void;
};

const visibleSessions = new Set<TerminalSession>();
const renderers = new VisibleRenderers<TerminalSession>(
  (session, onLost) => session.attachRenderer(onLost),
  (session) => session.refreshRenderer(),
);

// The terminal for one tab (xterm.js + the PTY on the Rust side)
export class TerminalSession {
  readonly id: number;
  readonly element: HTMLDivElement;
  private terminal: Terminal | null = null;
  private search: SearchAddon | null = null;
  // Called when the search match count changes (when output grows, the addon recounts on its own and reports it)
  onFindResults: ((results: FindResults) => void) | null = null;
  // Whether a search is in progress. While searching, stop the auto-scroll from the top (moving to a match near the start sets viewportY to 0,
  // and without stopping it, it is pulled back to the bottom within a second and the match can no longer be seen)
  private finding = false;
  private resizeObserver: ResizeObserver | null = null;
  private scrollPollingInterval: ReturnType<typeof setInterval> | null = null;
  // Flicker prevention: variables for write buffering
  private writeBufferData = '';
  // Output that arrived before xterm was opened (start_shell is sent before open)
  private preOpenOutput = '';
  private writeBufferPending = false;
  private writeBufferTimer: ReturnType<typeof setTimeout> | null = null;
  // Adaptive rendering: adjust the delay based on how often updates come
  private lastWriteTime = 0;
  private recentWriteCount = 0;
  private adaptiveDelayMs = 16;
  private lastResizeTime = 0;
  // Serialize start_shell and terminal_input on a single Promise chain.
  // Tauri starts a separate task for each invoke, so if they are sent concurrently their arrival order is not guaranteed
  private inputQueue: Promise<unknown> = Promise.resolve();
  private pendingInputs = 0;
  private disposed = false;
  private active = false;
  private webglAddon: XtermModules['WebglAddon'] | null = null;
  // Apart from the queue limit on the Rust side (256), keep closures waiting for invoke to finish from piling up
  private static readonly MAX_PENDING_INPUTS = 512;

  constructor(id: number, host: HTMLElement) {
    this.id = id;
    this.element = document.createElement('div');
    this.element.className = 'absolute inset-0 overflow-hidden ps-2';
    this.element.style.backgroundColor = TERMINAL_BG_COLOR;
    // Hidden terminals retain their PTY size; fitting is deferred until they are shown.
    this.element.style.display = 'none';
    host.appendChild(this.element);
  }

  async open(options: TerminalSessionOptions) {
    const { WebglAddon, Terminal, Unicode11Addon, WebLinksAddon, SearchAddon } = await loadXtermModules();
    // If the tab was closed while the module was loading, do not create xterm on the detached element
    if (this.disposed) return;

    const terminal = new Terminal({
      cursorBlink: true,
      fontSize: TERMINAL_FONT_SIZE,
      letterSpacing: 0,
      lineHeight: 1.2,
      fontFamily: FONT_FAMILY,
      theme: {
        background: TERMINAL_BG_COLOR,
        foreground: TERMINAL_FG_COLOR,
      },
      allowProposedApi: true,
      // For OSC 8 hyperlinks. If not set, xterm shows a confirmation dialog with confirm()
      linkHandler: {
        activate: openLinkWithModifier,
      },
    });
    this.terminal = terminal;
    this.webglAddon = WebglAddon;

    // Load the Unicode11 addon
    terminal.loadAddon(new Unicode11Addon());
    terminal.unicode.activeVersion = '11';

    terminal.loadAddon(new WebLinksAddon(openLinkWithModifier));

    // Cmd+F search. The addon caches the text of each line and only discards it on line feeds, cursor moves and resizes.
    // When a full-screen app moves the cursor back to the same place and redraws, the search would run on stale text, so discard it on every write.
    // The addon also recounts matches in onWriteParsed, so subscribe before loadAddon so that we discard first.
    // This is a private method, so do nothing if it is missing (the same workaround as search.ts in cyberneura/astragal)
    const search = new SearchAddon({ highlightLimit: TERMINAL_FIND_HIGHLIGHT_LIMIT });
    terminal.onWriteParsed(() => (search as unknown as { _destroyLinesCache?: () => void })._destroyLinesCache?.());
    terminal.loadAddon(search);
    search.onDidChangeResults((results) => this.onFindResults?.(results));
    this.search = search;
    if (options.onOutput) terminal.onWriteParsed(options.onOutput);

    terminal.open(this.element);
    if (this.active) {
      visibleSessions.add(this);
      renderers.sync([...visibleSessions]);
    }

    if (this.preOpenOutput) {
      const buffered = this.preOpenOutput;
      this.preOpenOutput = '';
      this.write(buffered);
    }

    // Key handler that turns Shift + Enter into Alt + Enter
    terminal.attachCustomKeyEventHandler((event: KeyboardEvent) => {
      if (
        event.type === 'keydown' &&
        event.key === 'Enter' &&
        event.shiftKey &&
        !event.ctrlKey &&
        !event.altKey &&
        !event.metaKey
      ) {
        event.preventDefault();
        event.stopPropagation();

        // Send the Alt+Enter sequence (ESC + CR)
        this.sendInput('\x1b\r').catch((e) => console.error('Failed to send input:', e));
        return false;
      }
      return true;
    });

    terminal.onData((data: string) => {
      this.sendInput(data).catch((e) => console.error('Failed to send input:', e));
    });

    terminal.onResize((size: { cols: number; rows: number }) => {
      // Put it on the same queue as input so that it does not go out before start_shell
      this.enqueue(() => invoke('terminal_resize', { id: this.id, cols: size.cols, rows: size.rows })).catch((e) =>
        console.warn('Failed to resize PTY:', e),
      );
    });

    terminal.onTitleChange(options.onTitleChange);

    // Every second, if the view is at the very top, scroll to the bottom
    this.scrollPollingInterval = setInterval(() => {
      if (!this.finding && terminal.buffer.active.viewportY === 0) {
        terminal.scrollToBottom();
      }
    }, 1000);

    this.resizeObserver = new ResizeObserver(() => {
      const now = Date.now();
      if (now - this.lastResizeTime < 100) {
        return;
      }
      this.lastResizeTime = now;
      setTimeout(() => this.fitToElement(), 30);
    });
    this.resizeObserver.observe(this.element);

    // Initial resize
    setTimeout(() => this.fitToElement(), 100);
  }

  // Start the shell on the Rust side. Later input is sent after the start has finished.
  // invoke is sent synchronously rather than on the queue's continuation, and later input is queued behind it.
  // plain is a bare shell that does not run startupCommand (the terminal opened beside a chat tab)
  start(generation: number, target: string, agent: Agent, cwd?: string, plain = false): Promise<void> {
    const started = invoke('start_shell', { id: this.id, generation, target, agent, cwd, plain }).then(async () => {
      // A terminal_resize sent before the start was addressed to an unregistered session and dropped, so send the current size again.
      // Even if this fails the shell is running, so do not treat it as a start failure
      if (this.terminal) {
        await invoke('terminal_resize', { id: this.id, cols: this.terminal.cols, rows: this.terminal.rows }).catch(
          (e) => console.warn('Failed to resize PTY after start:', e),
        );
      }
    });
    this.pendingInputs += 1;
    const tracked = started.finally(() => {
      this.pendingInputs -= 1;
    });
    // Later enqueue calls are queued behind this
    this.inputQueue = this.inputQueue.catch(() => {}).then(() => tracked);
    return tracked;
  }

  sendInput(data: string): Promise<void> {
    return this.enqueue(() => invoke('terminal_input', { id: this.id, data }));
  }

  private enqueue(task: () => Promise<void>): Promise<void> {
    if (this.pendingInputs >= TerminalSession.MAX_PENDING_INPUTS) {
      return Promise.reject(new Error('Too many pending inputs'));
    }
    this.pendingInputs += 1;
    // Run the following steps even if the previous one failed (input after a failed start gets an Err from the Rust side)
    const next = this.inputQueue
      .catch(() => {})
      .then(task)
      .finally(() => {
        this.pendingInputs -= 1;
      });
    this.inputQueue = next;
    return next;
  }

  focus() {
    this.terminal?.focus();
  }

  // Select the next (1) / previous (-1) match. incremental is the search run on each keystroke; it stays on the current match as long as that match still fits the term.
  // With an empty term it only clears the highlight and selection, and no count is reported
  find(term: string, direction: 1 | -1, incremental: boolean) {
    const search = this.search;
    if (!search) return;
    this.finding = true;
    const options = { ...TERMINAL_FIND_OPTIONS, incremental };
    if (direction === 1) search.findNext(term, options);
    else search.findPrevious(term, options);
  }

  // Clear the highlight. Keep the selection of the current match (so that what was found can be copied with Cmd+C as is).
  // On each output the addon schedules a recount 200ms later and searches again with the term at that time. If that runs right after closing,
  // it searches with the cleared (empty) term and drops the selection, so cancel the scheduled recount. This is a private property, so do nothing if it is missing
  clearFind() {
    this.finding = false;
    const search = this.search;
    if (!search) return;
    const internals = search as unknown as { _highlightTimeout?: ReturnType<typeof setTimeout> };
    if (internals._highlightTimeout) clearTimeout(internals._highlightTimeout);
    search.clearDecorations();
  }

  getSelection(): string {
    return this.terminal?.getSelection() ?? '';
  }

  // The text of the last `lines` lines of the normal buffer (used for the tab name and summary). Even while a full-screen app such as vim is showing,
  // what was typed in the shell before it says more about what the tab is for, so the alternate buffer is not read
  recentText(lines: number): string {
    const buffer = this.terminal?.buffer.normal;
    if (!buffer) return '';
    const out: string[] = [];
    for (let y = Math.max(0, buffer.length - lines); y < buffer.length; y++) {
      out.push(buffer.getLine(y)?.translateToString(true) ?? '');
    }
    return out.join('\n').trim();
  }

  setActive(active: boolean) {
    if (this.disposed || this.active === active) return;
    this.active = active;
    this.element.style.display = active ? '' : 'none';
    if (active && this.terminal) visibleSessions.add(this);
    else visibleSessions.delete(this);
    renderers.sync([...visibleSessions]);
    if (active) this.refreshRenderer();
  }

  /** Position and size within the pane (CSS values). The element is never reparented (that would drop the textarea's focus and an IME composition) */
  place(rect: { left: string; top: string; width: string; height: string }) {
    Object.assign(this.element.style, rect);
  }

  // Write output received from Rust (adaptive rendering)
  write(payload: string) {
    const terminal = this.terminal;
    if (!terminal) {
      this.preOpenOutput += payload;
      return;
    }

    // Detect escape sequences that indicate a full-screen redraw
    // \x1b[2J = clear screen, \x1b[?1049h = alternate buffer
    // \x1b[H (cursor home) comes often, so it is excluded
    const hasScreenClear = payload.includes('\x1b[2J') || payload.includes('\x1b[?1049');

    // Track how often updates come
    const now = Date.now();
    if (now - this.lastWriteTime < 50) {
      this.recentWriteCount = Math.min(this.recentWriteCount + 1, 10);
    } else {
      this.recentWriteCount = Math.max(0, this.recentWriteCount - 2);
    }
    this.lastWriteTime = now;

    // Increase the delay when updates are frequent or the screen was cleared
    if (hasScreenClear || this.recentWriteCount > 5) {
      this.adaptiveDelayMs = 50; // 20 fps
    } else if (this.recentWriteCount > 2) {
      this.adaptiveDelayMs = 33; // 30 fps
    } else {
      this.adaptiveDelayMs = 16; // 60 fps
    }

    this.writeBufferData += payload;

    if (!this.writeBufferPending) {
      this.writeBufferPending = true;
      // Check the scroll position before writing (whether it is at the very top)
      const isAtTop = !this.finding && terminal.buffer.active.viewportY === 0;

      this.writeBufferTimer = setTimeout(() => {
        if (this.writeBufferData) {
          terminal.write(this.writeBufferData, () => {
            // After the write finishes, if it was at the very top, scroll to the bottom automatically
            if (isAtTop) {
              terminal.scrollToBottom();
            }
          });
          this.writeBufferData = '';
        }
        this.writeBufferPending = false;
        this.writeBufferTimer = null;
      }, this.adaptiveDelayMs);
    }
  }

  attachRenderer(onLost: () => void): (() => void) | null {
    return this.terminal && this.webglAddon ? attachWebgl(this.terminal, this.webglAddon, onLost) : null;
  }

  refreshRenderer() {
    this.fitToElement();
    if (this.active && this.terminal) this.terminal.refresh(0, this.terminal.rows - 1);
  }

  private fitToElement() {
    const terminal = this.terminal;
    if (!terminal || !this.active || this.disposed) return;

    const terminalRect = this.element.getBoundingClientRect();
    const availableWidth = terminalRect.width - 20;
    const availableHeight = terminalRect.height - 5;

    // Use the current renderer's cell dimensions: WebGL and DOM round differently.
    const core = terminal as unknown as {
      _core?: { _renderService?: { dimensions?: { css: { cell: { width: number; height: number } } } } };
    };
    const cell = core._core?._renderService?.dimensions?.css.cell;
    const measured = cell && cell.width > 0 && cell.height > 0 ? cell : this.measureCell();
    const charWidth = cell && cell.width > 0 ? cell.width : measured.width;
    const lineHeight = cell && cell.height > 0 ? cell.height : measured.height;
    const cols = Math.floor(availableWidth / charWidth);
    const rows = Math.floor(availableHeight / lineHeight);

    const finalCols = Math.max(cols, 20);
    const finalRows = Math.max(rows, 5);

    if (terminal.cols !== finalCols || terminal.rows !== finalRows) {
      terminal.resize(finalCols, finalRows);
    }
  }

  /** An estimate of the cell size, for the time before the renderer knows it */
  private measureCell(): { width: number; height: number } {
    const measurer = document.createElement('div');
    measurer.style.position = 'absolute';
    measurer.style.visibility = 'hidden';
    measurer.style.fontFamily = FONT_FAMILY;
    measurer.style.fontSize = `${TERMINAL_FONT_SIZE}px`;
    measurer.style.lineHeight = '1.2';
    measurer.style.whiteSpace = 'pre';
    measurer.textContent = 'M'.repeat(10);

    // Never in document.body: a new last child there makes WebKit compute the styles of the whole page again (:last-child rules),
    // once for adding and once for removing, which takes 0.1 s and more with long conversations open
    this.element.appendChild(measurer);
    const rect = measurer.getBoundingClientRect();
    measurer.remove();
    return { width: (rect.width / 10) * 0.95, height: rect.height * 1.34 };
  }

  dispose() {
    this.disposed = true;
    visibleSessions.delete(this);
    renderers.release(this);
    renderers.sync([...visibleSessions]);
    if (this.scrollPollingInterval !== null) {
      clearInterval(this.scrollPollingInterval);
    }
    if (this.writeBufferTimer !== null) {
      clearTimeout(this.writeBufferTimer);
    }
    this.resizeObserver?.disconnect();
    this.terminal?.dispose();
    this.terminal = null;
    this.element.remove();
  }
}
