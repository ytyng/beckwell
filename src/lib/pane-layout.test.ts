import { describe, expect, it } from 'vitest';
import {
  addToGroups,
  clampToGrid,
  gridFor,
  groupsOf,
  moveInGroups,
  neighbor,
  regroup,
  slotAt,
  slotAtPoint,
  slotRect,
  slotsForGroup,
  slotsOf,
  type GroupEntry,
} from './pane-layout';

const ids = (groups: { key: number; ids: number[] }[]) => groups.map((group) => group.ids);
const entries = (...groups: number[][]): GroupEntry[] => groups.flatMap((group, key) => group.map((id) => ({ id, group: key })));

describe('grid', () => {
  it('adds a column or row for each breakpoint the size goes past, not when it is equal', () => {
    // Arrange
    const breakpoints = { columnBreakpoints: [1100, 1800], rowBreakpoints: [800] };

    // Act / Assert
    expect(gridFor(1100, 800, breakpoints)).toEqual({ cols: 1, rows: 1 });
    expect(gridFor(1101, 801, breakpoints)).toEqual({ cols: 2, rows: 2 });
    expect(gridFor(2000, 500, breakpoints)).toEqual({ cols: 3, rows: 1 });
    expect(gridFor(9999, 9999, { columnBreakpoints: [1, 2, 3, 4, 5], rowBreakpoints: [] })).toEqual({ cols: 4, rows: 1 });
  });

  it('numbers slots independently of the grid size and walks them in reading order', () => {
    // Act / Assert
    expect(slotsOf({ cols: 2, rows: 2 })).toEqual([slotAt(0, 0), slotAt(0, 1), slotAt(1, 0), slotAt(1, 1)]);
    expect(slotAt(1, 0)).toBe(4);
    expect(clampToGrid(slotAt(1, 3), { cols: 2, rows: 1 })).toBe(slotAt(0, 1));
  });

  it('finds neighbors without wrapping around', () => {
    // Arrange
    const grid = { cols: 2, rows: 2 };

    // Act / Assert
    expect(neighbor(slotAt(0, 0), grid, 'right')).toBe(slotAt(0, 1));
    expect(neighbor(slotAt(0, 0), grid, 'down')).toBe(slotAt(1, 0));
    expect(neighbor(slotAt(0, 0), grid, 'left')).toBeNull();
    expect(neighbor(slotAt(1, 1), grid, 'down')).toBeNull();
  });

  it('places slots in percent and finds the slot under a point', () => {
    // Arrange
    const grid = { cols: 2, rows: 1 };

    // Act / Assert
    expect(slotRect(slotAt(0, 1), grid)).toEqual({ left: 50, top: 0, width: 50, height: 100 });
    expect(slotAtPoint(0.49, 0.5, grid)).toBe(slotAt(0, 0));
    expect(slotAtPoint(0.5, 0.5, grid)).toBe(slotAt(0, 1));
    expect(slotAtPoint(1, 1, grid)).toBe(slotAt(0, 1));
  });
});

describe('groups', () => {
  it('splits the tab order into groups of the pane count', () => {
    // Act / Assert
    expect(ids(groupsOf(regroup([1, 2, 3, 4, 5], 2)))).toEqual([[1, 2], [3, 4], [5]]);
    expect(ids(groupsOf(regroup([1, 2], 1)))).toEqual([[1], [2]]);
  });

  it('adds a new tab to the visible group when it has room, otherwise starts a group at the end', () => {
    // Arrange
    const start = entries([1, 2], [3]);

    // Act
    const roomy = addToGroups(start, 4, 1, 2);
    const full = addToGroups(start, 4, 0, 2);
    const none = addToGroups([], 1, null, 2);

    // Assert
    expect(ids(groupsOf(roomy))).toEqual([[1, 2], [3, 4]]);
    expect(ids(groupsOf(full))).toEqual([[1, 2], [3], [4]]);
    expect(ids(groupsOf(none))).toEqual([[1]]);
  });

  it('adds into the visible group in the middle of the bar, keeping the order around it', () => {
    // Act
    const added = addToGroups(entries([1, 2], [3], [4, 5]), 6, 1, 2);

    // Assert
    expect(added.map((entry) => entry.id)).toEqual([1, 2, 3, 6, 4, 5]);
    expect(ids(groupsOf(added))).toEqual([[1, 2], [3, 6], [4, 5]]);
  });

  it('moves a tab into another group and pushes the overflow into a new group right after it', () => {
    // Arrange
    const start = entries([1, 2], [3, 4]);

    // Act
    const moved = moveInGroups(start, [1], 3, false, 2)!;

    // Assert
    expect(ids(groupsOf(moved))).toEqual([[2], [3, 1], [4]]);
    expect(groupsOf(moved).map((group) => group.key)).toEqual([0, 1, 2]);
  });

  it('moves several tabs next to each other and splits a large overflow into groups of the pane count', () => {
    // Arrange
    const start = entries([1, 2], [3, 4], [5, 6]);

    // Act
    const moved = moveInGroups(start, [1, 4, 5], 2, false, 2)!;

    // Assert
    expect(ids(groupsOf(moved))).toEqual([[2, 1], [4, 5], [3], [6]]);
    expect(groupsOf(moved).map((group) => group.key)).toEqual([0, 3, 1, 2]);
  });

  it('removes a group emptied by the move and keeps the other keys', () => {
    // Arrange
    const start = entries([1], [2, 3], [4]);

    // Act
    const moved = moveInGroups(start, [1], 4, true, 2)!;

    // Assert
    expect(groupsOf(moved)).toEqual([
      { key: 1, ids: [2, 3] },
      { key: 2, ids: [1, 4] },
    ]);
  });

  it('reorders within a single pane (one tab per group) like a plain list', () => {
    // Act
    const moved = moveInGroups(regroup([1, 2, 3], 1), [3], 1, true, 1)!;

    // Assert
    expect(moved.map((entry) => entry.id)).toEqual([3, 1, 2]);
    expect(new Set(moved.map((entry) => entry.group)).size).toBe(3);
  });

  it('returns null when nothing changes', () => {
    // Arrange
    const start = entries([1, 2], [3]);

    // Act / Assert
    expect(moveInGroups(start, [1], 1, true, 2)).toBeNull();
    expect(moveInGroups(start, [1], 2, true, 2)).toBeNull();
    expect(moveInGroups(start, [9], 2, true, 2)).toBeNull();
  });

  it('puts the visible group in reading order and drops tabs beyond the panes', () => {
    // Act
    const slots = slotsForGroup([7, 8, 9], { cols: 2, rows: 1 });

    // Assert
    expect([...slots]).toEqual([
      [slotAt(0, 0), 7],
      [slotAt(0, 1), 8],
    ]);
  });
});
