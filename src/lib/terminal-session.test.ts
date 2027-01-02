// @vitest-environment jsdom
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { TerminalSession } from './terminal-session';

const xterm = vi.hoisted(() => ({ cell: { width: 0, height: 0 }, resized: [] as [number, number][] }));

vi.mock('@tauri-apps/api/core', () => ({ invoke: async () => null }));
vi.mock('@tauri-apps/plugin-opener', () => ({ openUrl: async () => {} }));
vi.mock('$lib/terminal-webgl', () => ({ attachWebgl: () => () => {} }));
vi.mock('@xterm/addon-webgl', () => ({ WebglAddon: class {} }));
vi.mock('@xterm/addon-unicode11', () => ({ Unicode11Addon: class {} }));
vi.mock('@xterm/addon-web-links', () => ({ WebLinksAddon: class {} }));
vi.mock('@xterm/addon-search', () => ({ SearchAddon: class { onDidChangeResults() {} } }));
vi.mock('@xterm/xterm', () => ({
  Terminal: class {
    cols = 80;
    rows = 24;
    unicode = {};
    buffer = { active: { viewportY: 1 } };
    _core = { _renderService: { dimensions: { css: { cell: xterm.cell } } } };
    loadAddon() {}
    onWriteParsed() {}
    open() {}
    attachCustomKeyEventHandler() {}
    onData() {}
    onResize() {}
    onTitleChange() {}
    refresh() {}
    dispose() {}
    resize(cols: number, rows: number) {
      xterm.resized.push([cols, rows]);
    }
  },
}));

let host: HTMLElement;
let session: TerminalSession;

beforeEach(async () => {
  Object.defineProperty(document, 'fonts', { configurable: true, value: { ready: Promise.resolve(), load: async () => [] } });
  globalThis.ResizeObserver = class {
    observe() {}
    disconnect() {}
  } as unknown as typeof ResizeObserver;
  // The terminal is 1020 x 505, and the 10 measured characters are 100 x 10
  vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(function (this: HTMLElement) {
    const measurer = this.textContent === 'M'.repeat(10) && this.childElementCount === 0;
    return (measurer ? { width: 100, height: 10 } : { width: 1020, height: 505 }) as DOMRect;
  });
  xterm.resized.length = 0;
  host = document.createElement('div');
  document.body.append(host);
  session = new TerminalSession(1, host);
  await session.open({ onTitleChange: () => {} });
});

afterEach(() => {
  session.dispose();
  host.remove();
  vi.restoreAllMocks();
});

/** What changes in document.body and in the terminal while it is shown */
function show() {
  const observer = new MutationObserver(() => {});
  observer.observe(document.body, { childList: true });
  const inside = new MutationObserver(() => {});
  inside.observe(session.element, { childList: true });
  session.setActive(true);
  return { body: observer.takeRecords().length, terminal: inside.takeRecords().length };
}

it('fits with the cell size of the renderer without touching the page', () => {
  Object.assign(xterm.cell, { width: 10, height: 20 });

  const changes = show();

  expect(changes).toEqual({ body: 0, terminal: 0 });
  expect(xterm.resized).toEqual([[100, 25]]);
});

it.each([
  { cell: { width: 10, height: 0 }, size: [100, 37] },
  { cell: { width: 0, height: 20 }, size: [105, 25] },
])('measures only what the renderer does not know ($cell)', ({ cell, size }) => {
  Object.assign(xterm.cell, cell);

  show();

  expect(xterm.resized).toEqual([size]);
});

it('measures inside the terminal, never in the body, while the renderer has no cell size', () => {
  Object.assign(xterm.cell, { width: 0, height: 0 });

  const changes = show();

  expect(changes).toEqual({ body: 0, terminal: 2 });
  // 9.5 x 13.4 per cell
  expect(xterm.resized).toEqual([[105, 37]]);
});
