// 区画の分割 (ウインドウの大きさで、タブの中身を縦横に並べる) の計算。DOM にも Tauri にも触らない。
// グリッドの計算は cyberneura/astragal の pane-layout.ts と同じ

/** 縦横それぞれの最大分割数 (ブレークポイント 3 つ) */
export const MAX_SPLITS = 4;

export type Grid = { cols: number; rows: number };

/** グリッドのセル。`row * MAX_SPLITS + col` で、グリッドの大きさに依らない (列や行が増減しても同じ位置は同じ番号) */
export type Slot = number;

export type Direction = 'left' | 'right' | 'up' | 'down';

export type PaneBreakpoints = { columnBreakpoints: number[]; rowBreakpoints: number[] };

export const DEFAULT_PANE_BREAKPOINTS: PaneBreakpoints = { columnBreakpoints: [1100], rowBreakpoints: [] };

export function slotAt(row: number, col: number): Slot {
  return row * MAX_SPLITS + col;
}

export function rowOf(slot: Slot): number {
  return Math.floor(slot / MAX_SPLITS);
}

export function colOf(slot: Slot): number {
  return slot % MAX_SPLITS;
}

/** 表示領域の大きさから分割数を決める。値を「超えた」ブレークポイントの数だけ増える (ちょうど同じ幅では増えない) */
export function gridFor(width: number, height: number, breakpoints: PaneBreakpoints): Grid {
  const splits = (size: number, points: readonly number[]) => Math.min(MAX_SPLITS, 1 + points.filter((point) => size > point).length);
  return { cols: splits(width, breakpoints.columnBreakpoints), rows: splits(height, breakpoints.rowBreakpoints) };
}

export function capacityOf(grid: Grid): number {
  return grid.cols * grid.rows;
}

/** グリッドのスロットを読み順 (左上から右へ、次の行へ) で返す */
export function slotsOf(grid: Grid): Slot[] {
  const slots: Slot[] = [];
  for (let row = 0; row < grid.rows; row++) {
    for (let col = 0; col < grid.cols; col++) slots.push(slotAt(row, col));
  }
  return slots;
}

/** グリッドの外のスロットを、行と列をそれぞれ端に寄せた位置へ移す */
export function clampToGrid(slot: Slot, grid: Grid): Slot {
  return slotAt(Math.min(rowOf(slot), grid.rows - 1), Math.min(colOf(slot), grid.cols - 1));
}

/** 隣のスロット。端なら null (回り込まない) */
export function neighbor(slot: Slot, grid: Grid, direction: Direction): Slot | null {
  const row = rowOf(slot) + (direction === 'down' ? 1 : direction === 'up' ? -1 : 0);
  const col = colOf(slot) + (direction === 'right' ? 1 : direction === 'left' ? -1 : 0);
  if (row < 0 || col < 0 || row >= grid.rows || col >= grid.cols) return null;
  return slotAt(row, col);
}

/** スロットの位置と大きさ (表示領域に対する %) */
export function slotRect(slot: Slot, grid: Grid): { left: number; top: number; width: number; height: number } {
  return { left: (colOf(slot) * 100) / grid.cols, top: (rowOf(slot) * 100) / grid.rows, width: 100 / grid.cols, height: 100 / grid.rows };
}

/** 表示領域の中の点 (0〜1 の割合) のスロット */
export function slotAtPoint(x: number, y: number, grid: Grid): Slot {
  const col = Math.min(grid.cols - 1, Math.max(0, Math.floor(x * grid.cols)));
  const row = Math.min(grid.rows - 1, Math.max(0, Math.floor(y * grid.rows)));
  return slotAt(row, col);
}

// ---- タブのグループ ----
// タブはタブバーの並びのまま、グループの番号 (group) を持つ。同じ番号のタブは並びの中で連続する。
// 番号は付け直さない (見えているグループを番号で追うため)。新しいグループには使われていない番号を振る

export type GroupEntry = { id: number; group: number };

/** 並びの順のグループ (同じ番号が連続する所ごと) */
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

function unusedKey(entries: readonly GroupEntry[]): number {
  return entries.reduce((max, entry) => Math.max(max, entry.group), -1) + 1;
}

/** 区画の数が変わった時・開き直した時。並びの順に、区画の数ずつのグループに分け直す */
export function regroup(ids: readonly number[], capacity: number): GroupEntry[] {
  return ids.map((id, index) => ({ id, group: Math.floor(index / Math.max(1, capacity)) }));
}

/** 新しいタブを足す。見えているグループに空きがあればその末尾へ、無ければ並びの末尾に新しいグループを作る */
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
 * source を target の前 (before) か後ろへ移し、target のグループに入れる。溢れた分 (末尾のタブ) は直後に新しいグループを作る。
 * 並びもグループも変わらない時は null
 */
export function moveInGroups(entries: readonly GroupEntry[], sourceId: number, targetId: number, before: boolean, capacity: number): GroupEntry[] | null {
  if (sourceId === targetId) return null;
  const groups = groupsOf(entries);
  const source = groups.find((group) => group.ids.includes(sourceId));
  const destination = groups.find((group) => group.ids.includes(targetId));
  if (!source || !destination) return null;
  source.ids.splice(source.ids.indexOf(sourceId), 1);
  destination.ids.splice(destination.ids.indexOf(targetId) + (before ? 0 : 1), 0, sourceId);
  const kept = groups.filter((group) => group.ids.length > 0);
  const index = kept.indexOf(destination);
  if (destination.ids.length > Math.max(1, capacity)) {
    kept.splice(index + 1, 0, { key: unusedKey(entries), ids: destination.ids.splice(Math.max(1, capacity)) });
  }
  const moved = flatten(kept);
  const same = moved.length === entries.length && moved.every((entry, i) => entry.id === entries[i].id && entry.group === entries[i].group);
  return same ? null : moved;
}

/** 見えているグループのタブを、左上から読み順でスロットに置く */
export function slotsForGroup(ids: readonly number[], grid: Grid): Map<Slot, number> {
  const cells = slotsOf(grid);
  const slots = new Map<Slot, number>();
  ids.slice(0, cells.length).forEach((id, index) => slots.set(cells[index], id));
  return slots;
}
