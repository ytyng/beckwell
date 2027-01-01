// Calculations for split panes (laying tab contents out side by side by window size). Touches neither the DOM nor Tauri.
// The grid calculations are the same as cyberneura/astragal's pane-layout.ts

/** The maximum number of splits in each direction (3 breakpoints) */
export const MAX_SPLITS = 4;

export type Grid = { cols: number; rows: number };

/** A grid cell. `row * MAX_SPLITS + col`, independent of the grid size (the same position keeps its number as columns or rows come and go) */
export type Slot = number;

export type Direction = 'left' | 'right' | 'up' | 'down';

export type PaneBreakpoints = { columnBreakpoints: number[]; rowBreakpoints: number[] };

export const DEFAULT_PANE_BREAKPOINTS: PaneBreakpoints = { columnBreakpoints: [], rowBreakpoints: [] };

export function slotAt(row: number, col: number): Slot {
  return row * MAX_SPLITS + col;
}

export function rowOf(slot: Slot): number {
  return Math.floor(slot / MAX_SPLITS);
}

export function colOf(slot: Slot): number {
  return slot % MAX_SPLITS;
}

/** The split counts for an area size. One more for each breakpoint the size goes past (an exactly equal size does not add one) */
export function gridFor(width: number, height: number, breakpoints: PaneBreakpoints): Grid {
  const splits = (size: number, points: readonly number[]) => Math.min(MAX_SPLITS, 1 + points.filter((point) => size > point).length);
  return { cols: splits(width, breakpoints.columnBreakpoints), rows: splits(height, breakpoints.rowBreakpoints) };
}

export function capacityOf(grid: Grid): number {
  return grid.cols * grid.rows;
}

/** The grid's slots in reading order (left to right from the top left, then the next row) */
export function slotsOf(grid: Grid): Slot[] {
  const slots: Slot[] = [];
  for (let row = 0; row < grid.rows; row++) {
    for (let col = 0; col < grid.cols; col++) slots.push(slotAt(row, col));
  }
  return slots;
}

/** Moves a slot outside the grid to the nearest edge in row and column */
export function clampToGrid(slot: Slot, grid: Grid): Slot {
  return slotAt(Math.min(rowOf(slot), grid.rows - 1), Math.min(colOf(slot), grid.cols - 1));
}

/** The neighboring slot. null at an edge (no wrapping) */
export function neighbor(slot: Slot, grid: Grid, direction: Direction): Slot | null {
  const row = rowOf(slot) + (direction === 'down' ? 1 : direction === 'up' ? -1 : 0);
  const col = colOf(slot) + (direction === 'right' ? 1 : direction === 'left' ? -1 : 0);
  if (row < 0 || col < 0 || row >= grid.rows || col >= grid.cols) return null;
  return slotAt(row, col);
}

/** A slot's position and size (% of the area) */
export function slotRect(slot: Slot, grid: Grid): { left: number; top: number; width: number; height: number } {
  return { left: (colOf(slot) * 100) / grid.cols, top: (rowOf(slot) * 100) / grid.rows, width: 100 / grid.cols, height: 100 / grid.rows };
}

/** The slot at a point in the area (fractions from 0 to 1) */
export function slotAtPoint(x: number, y: number, grid: Grid): Slot {
  const col = Math.min(grid.cols - 1, Math.max(0, Math.floor(x * grid.cols)));
  const row = Math.min(grid.rows - 1, Math.max(0, Math.floor(y * grid.rows)));
  return slotAt(row, col);
}

// ---- Tab groups ----
// Tabs stay in tab bar order and carry a group number (group). Tabs with the same number are contiguous in that order.
// Numbers are never reassigned (the visible group is tracked by its number). A new group gets an unused number

export type GroupEntry = { id: number; group: number };

/** The groups in order (each run of the same number) */
export function groupsOf(entries: readonly GroupEntry[]): { key: number; ids: number[] }[] {
  const groups: { key: number; ids: number[] }[] = [];
  for (const entry of entries) {
    const last = groups.at(-1);
    if (last && last.key === entry.group) last.ids.push(entry.id);
    else groups.push({ key: entry.group, ids: [entry.id] });
  }
  return groups;
}

function flatten(groups: readonly { key: number; ids: number[] }[]): GroupEntry[] {
  return groups.flatMap((group) => group.ids.map((id) => ({ id, group: group.key })));
}

/** A number for a new group */
export function unusedKey(entries: readonly GroupEntry[]): number {
  return entries.reduce((max, entry) => Math.max(max, entry.group), -1) + 1;
}

/** When the pane count changes or tabs are reopened: regroups in order, pane-count tabs per group */
export function regroup(ids: readonly number[], capacity: number): GroupEntry[] {
  return ids.map((id, index) => ({ id, group: Math.floor(index / Math.max(1, capacity)) }));
}

/** Adds a new tab: to the end of the visible group if it has room, otherwise as a new group at the end */
export function addToGroups(entries: readonly GroupEntry[], id: number, visibleKey: number | null, capacity: number): GroupEntry[] {
  const groups = groupsOf(entries);
  const visible = groups.find((group) => group.key === visibleKey);
  if (visible && visible.ids.length < capacity) {
    visible.ids.push(id);
    return flatten(groups);
  }
  return [...entries, { id, group: unusedKey(entries) }];
}

/**
 * Moves the sources, next to each other, before (before) or after target, into target's group. The overflow (the tabs at the end)
 * starts new groups right after it. null when neither the order nor the groups change
 */
export function moveInGroups(entries: readonly GroupEntry[], sourceIds: readonly number[], targetId: number, before: boolean, capacity: number): GroupEntry[] | null {
  if (sourceIds.includes(targetId) || !sourceIds.every((id) => entries.some((entry) => entry.id === id))) return null;
  const groups = groupsOf(entries);
  const destination = groups.find((group) => group.ids.includes(targetId));
  if (!destination) return null;
  for (const group of groups) group.ids = group.ids.filter((id) => !sourceIds.includes(id));
  destination.ids.splice(destination.ids.indexOf(targetId) + (before ? 0 : 1), 0, ...sourceIds);
  const kept = groups.filter((group) => group.ids.length > 0);
  const size = Math.max(1, capacity);
  const overflow = destination.ids.splice(size);
  const firstKey = unusedKey(entries);
  const added: typeof groups = [];
  while (overflow.length > 0) added.push({ key: firstKey + added.length, ids: overflow.splice(0, size) });
  kept.splice(kept.indexOf(destination) + 1, 0, ...added);
  const moved = flatten(kept);
  const same = moved.length === entries.length && moved.every((entry, i) => entry.id === entries[i].id && entry.group === entries[i].group);
  return same ? null : moved;
}

/** Puts the visible group's tabs into slots in reading order from the top left */
export function slotsForGroup(ids: readonly number[], grid: Grid): Map<Slot, number> {
  const cells = slotsOf(grid);
  const slots = new Map<Slot, number>();
  ids.slice(0, cells.length).forEach((id, index) => slots.set(cells[index], id));
  return slots;
}
