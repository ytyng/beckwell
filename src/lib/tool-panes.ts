// The panes of a tab: the chat (or the terminal of a terminal tab) and the tool panes around it.
//
// The layout is a row of columns, each with one or more panes stacked in it. It always holds every pane, so a closed one comes back
// where it was. One layout is shared by all tabs and kept in localStorage; which panes are open is per tab.
// Sizes are weights, turned into pixels here, so nothing depends on the DOM

import type { BackgroundTask } from '$ai-chat/types.ts';

export const PANE_IDS = ['chat', 'files', 'preview', 'terminal', 'subagents', 'background'] as const;
export type PaneId = (typeof PANE_IDS)[number];
export type ToolPaneId = Exclude<PaneId, 'chat'>;
export const TOOL_PANE_IDS = PANE_IDS.filter((id): id is ToolPaneId => id !== 'chat');

export const PANE_TITLES: Record<PaneId, string> = {
  chat: 'Chat',
  files: 'Files',
  preview: 'Preview',
  terminal: 'Terminal',
  subagents: 'Sub-agents',
  background: 'Background processes',
};

export type PaneLayout = { width: number; panes: { id: PaneId; height: number }[] }[];
export type Box = { left: number; top: number; width: number; height: number };
// The bar between two columns (dragged sideways), or between two panes of a column. index is the position of the one before it among the visible ones
export type Divider = { kind: 'column'; index: number; box: Box } | { kind: 'row'; column: number; index: number; box: Box };
export type DropSide = 'left' | 'right' | 'above' | 'below';

// From which window width a pane opens by itself (`toolPanes` in config.yaml). 0: never
export type ToolPaneWidths = { terminalMinWidth: number; previewMinWidth: number; filesMinWidth: number; listsMinWidth: number };
export const DEFAULT_TOOL_PANE_WIDTHS: ToolPaneWidths = { terminalMinWidth: 1000, previewMinWidth: 1200, filesMinWidth: 1400, listsMinWidth: 1400 };

// Panes the user opened (true) or closed (false) in a tab. The others follow the window width
export type PaneToggles = Partial<Record<ToolPaneId, boolean>>;

/** What a chat tab tells its tool panes */
export type ToolContext = {
  // The directory the agent works in. null: the target's default one
  cwd: string | null;
  // cwd is known: the agent was started (or could not be)
  settled: boolean;
  project: string | null;
  // Counts up when files may have changed
  filesRevision: number;
  backgroundTasks: BackgroundTask[];
};

export const GUTTER = 5;
const MAX_STACK = 3;
const MIN_HEIGHT = 100;
const minWidth = (id: PaneId) => (id === 'chat' ? 320 : 200);

export function defaultLayout(): PaneLayout {
  const column = (width: number, ...ids: PaneId[]) => ({ width, panes: ids.map((id) => ({ id, height: 1 })) });
  // The chat and the terminal alone are 2:1
  return [column(2, 'chat'), column(0.8, 'files'), column(1.4, 'preview'), column(1, 'terminal'), column(0.8, 'subagents', 'background')];
}

const isWeight = (value: unknown): value is number => typeof value === 'number' && Number.isFinite(value) && value > 0;

/** The saved layout; the default one when it cannot be used (broken, or from a version with other panes) */
export function parseLayout(text: string | null | undefined): PaneLayout {
  try {
    const columns = JSON.parse(text ?? '') as unknown;
    if (!Array.isArray(columns)) return defaultLayout();
    const layout = columns.map(({ width, panes }) => ({ width, panes: panes.map(({ id, height }: { id: PaneId; height: number }) => ({ id, height })) })) as PaneLayout;
    const ids = layout.flatMap((column) => column.panes.map((pane) => pane.id));
    const complete = ids.length === PANE_IDS.length && PANE_IDS.every((id) => ids.includes(id));
    const sized = layout.every((column) => isWeight(column.width) && column.panes.length > 0 && column.panes.length <= MAX_STACK && column.panes.every((pane) => isWeight(pane.height)));
    return complete && sized ? layout : defaultLayout();
  } catch {
    return defaultLayout();
  }
}

/** Whether a pane opens by itself. content: whether it has something to show (a selected file, a sub-agent, a task) */
export function opensByWidth(id: ToolPaneId, windowWidth: number, widths: ToolPaneWidths, content: boolean): boolean {
  const from = { terminal: widths.terminalMinWidth, preview: widths.previewMinWidth, files: widths.filesMinWidth, subagents: widths.listsMinWidth, background: widths.listsMinWidth }[id];
  return from > 0 && windowWidth >= from && (content || id === 'terminal' || id === 'files');
}

function visible(layout: PaneLayout, open: ReadonlySet<PaneId>): PaneLayout {
  return layout.map((column) => ({ ...column, panes: column.panes.filter((pane) => open.has(pane.id)) })).filter((column) => column.panes.length > 0);
}

// Shares out total by weight, giving each at least its minimum. When even the minimums do not fit, they are shrunk evenly
function share(total: number, weights: number[], minimums: number[]): number[] {
  const needed = minimums.reduce((a, b) => a + b, 0);
  if (needed >= total) return minimums.map((min) => (Math.max(0, total) * min) / needed);
  const fixed = new Set<number>();
  for (;;) {
    const rest = total - [...fixed].reduce((sum, i) => sum + minimums[i], 0);
    const weight = weights.reduce((sum, w, i) => (fixed.has(i) ? sum : sum + w), 0);
    const sizes = weights.map((w, i) => (fixed.has(i) ? minimums[i] : (rest * w) / weight));
    const short = sizes.findIndex((size, i) => !fixed.has(i) && size < minimums[i]);
    if (short === -1) return sizes;
    fixed.add(short);
  }
}

const columnMinimum = (column: PaneLayout[number]) => Math.max(...column.panes.map((pane) => minWidth(pane.id)));
const columnSizes = (columns: PaneLayout, width: number) => share(width - GUTTER * (columns.length - 1), columns.map((c) => c.width), columns.map(columnMinimum));
const rowSizes = (column: PaneLayout[number], height: number) => share(height - GUTTER * (column.panes.length - 1), column.panes.map((p) => p.height), column.panes.map(() => MIN_HEIGHT));

/** Where the open panes and the bars between them are, in an area of this size (px) */
export function arrange(layout: PaneLayout, open: ReadonlySet<PaneId>, width: number, height: number): { boxes: Map<PaneId, Box>; dividers: Divider[] } {
  const columns = visible(layout, open);
  const boxes = new Map<PaneId, Box>();
  const dividers: Divider[] = [];
  let left = 0;
  columnSizes(columns, width).forEach((columnWidth, column) => {
    let top = 0;
    rowSizes(columns[column], height).forEach((paneHeight, index) => {
      boxes.set(columns[column].panes[index].id, { left, top, width: columnWidth, height: paneHeight });
      top += paneHeight;
      if (index < columns[column].panes.length - 1) dividers.push({ kind: 'row', column, index, box: { left, top, width: columnWidth, height: GUTTER } });
      top += GUTTER;
    });
    left += columnWidth;
    if (column < columns.length - 1) dividers.push({ kind: 'column', index: column, box: { left, top: 0, width: GUTTER, height } });
    left += GUTTER;
  });
  return { boxes, dividers };
}

// Moves delta px from the size after index to the one at index, within the minimums
function transfer(sizes: number[], minimums: number[], index: number, delta: number): number[] {
  const moved = Math.max(Math.min(0, minimums[index] - sizes[index]), Math.min(Math.max(0, sizes[index + 1] - minimums[index + 1]), delta));
  return sizes.map((size, i) => (i === index ? size + moved : i === index + 1 ? size - moved : size));
}

/** The layout after a bar is moved by delta px. Closed panes keep their weight, so the visible ones keep their sum */
export function resize(layout: PaneLayout, open: ReadonlySet<PaneId>, width: number, height: number, divider: Divider, delta: number): PaneLayout {
  const columns = visible(layout, open);
  const weigh = (sizes: number[], weights: number[]) => {
    const scale = weights.reduce((a, b) => a + b, 0) / sizes.reduce((a, b) => a + b, 0);
    return sizes.map((size) => Math.max(size * scale, 0.001));
  };
  if (divider.kind === 'column') {
    if (!columns[divider.index + 1]) return layout;
    const sizes = transfer(columnSizes(columns, width), columns.map(columnMinimum), divider.index, delta);
    const weights = new Map(weigh(sizes, columns.map((c) => c.width)).map((weight, i) => [columns[i].panes[0].id, weight]));
    return layout.map((column) => ({ ...column, width: column.panes.map((pane) => weights.get(pane.id)).find((w) => w !== undefined) ?? column.width }));
  }
  const column = columns[divider.column];
  if (!column?.panes[divider.index + 1]) return layout;
  const sizes = transfer(rowSizes(column, height), column.panes.map(() => MIN_HEIGHT), divider.index, delta);
  const weights = new Map(weigh(sizes, column.panes.map((p) => p.height)).map((weight, i) => [column.panes[i].id, weight]));
  return layout.map((c) => ({ ...c, panes: c.panes.map((pane) => ({ ...pane, height: weights.get(pane.id) ?? pane.height })) }));
}

/** Where a pane dragged to a point goes: beside the pane there (near its left or right edge), or above / below it. null: nowhere */
export function dropTarget(layout: PaneLayout, boxes: ReadonlyMap<PaneId, Box>, dragged: PaneId, x: number, y: number): { id: PaneId; side: DropSide; box: Box } | null {
  for (const [id, box] of boxes) {
    const [across, down] = [(x - box.left) / box.width, (y - box.top) / box.height];
    if (across < 0 || across >= 1 || down < 0 || down >= 1) continue;
    if (id === dragged) return null;
    const half = { width: box.width / 2, height: box.height / 2 };
    if (across < 0.25) return { id, side: 'left', box: { ...box, width: half.width } };
    if (across > 0.75) return { id, side: 'right', box: { ...box, left: box.left + half.width, width: half.width } };
    const column = layout.find((c) => c.panes.some((pane) => pane.id === id))!;
    if (column.panes.filter((pane) => pane.id !== dragged).length >= MAX_STACK) return null;
    return down < 0.5 ? { id, side: 'above', box: { ...box, height: half.height } } : { id, side: 'below', box: { ...box, top: box.top + half.height, height: half.height } };
  }
  return null;
}

/** Puts a pane beside, above or below another one */
export function movePane(layout: PaneLayout, id: PaneId, target: PaneId, side: DropSide): PaneLayout {
  if (id === target) return layout;
  const from = layout.find((column) => column.panes.some((pane) => pane.id === id))!;
  const rest = layout.map((column) => ({ ...column, panes: column.panes.filter((pane) => pane.id !== id) })).filter((column) => column.panes.length > 0);
  const at = rest.findIndex((column) => column.panes.some((pane) => pane.id === target));
  if (side === 'left' || side === 'right') {
    // Leaving a stack, it takes half of the width of the column it goes beside; a column of its own keeps its width
    const alone = from.panes.length === 1;
    const width = alone ? from.width : rest[at].width / 2;
    if (!alone) rest[at] = { ...rest[at], width };
    return rest.toSpliced(side === 'left' ? at : at + 1, 0, { width, panes: [{ id, height: 1 }] });
  }
  const column = rest[at];
  if (column.panes.length >= MAX_STACK) return layout;
  const index = column.panes.findIndex((pane) => pane.id === target);
  const height = column.panes[index].height / 2;
  const panes = column.panes.map((pane) => (pane.id === target ? { ...pane, height } : pane));
  rest[at] = { ...column, panes: panes.toSpliced(side === 'above' ? index : index + 1, 0, { id, height }) };
  return rest;
}

/** The text typed into a shell for a path, or null when it cannot be typed: agents choose the names, and a control character would act as a key */
export function shellPath(path: string, powershell = false): string | null {
  // eslint-disable-next-line no-control-regex
  if (/[\u0000-\u001f\u007f-\u009f]/.test(path)) return null;
  // PowerShell takes the curly quotes for quotes too
  if (powershell) return `'${path.replace(/['\u2018-\u201b]/g, '$&$&')}'`;
  return /^[\w@%+=:,./-]+$/.test(path) ? path : `'${path.replaceAll("'", `'\\''`)}'`;
}
