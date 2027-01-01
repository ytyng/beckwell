import { describe, expect, it } from 'vitest';
import { addToFamily, draggedTabs, dropPlace, familyParts, gatherFamilies, moveFamily, type FamilyEntry } from './tab-families';
import { groupsOf, type GroupEntry } from './pane-layout';

// Sub-agents are written as their main tab's ID and a digit: 11 and 12 belong to 1
const mainOf = (id: number) => (id >= 10 ? Math.floor(id / 10) : null);
const entries = (...groups: number[][]): FamilyEntry[] => groups.flatMap((group, key) => group.map((id) => ({ id, group: key, main: mainOf(id) })));
const singles = (...ids: number[]) => entries(...ids.map((id) => [id]));
const ids = (moved: readonly GroupEntry[]) => groupsOf(moved).map((group) => group.ids);
const order = (moved: readonly GroupEntry[]) => moved.map((entry) => entry.id);

/** Releases source on target, as the page does */
function drop(start: FamilyEntry[], sourceId: number, targetId: number, before: boolean, capacity = 1) {
  const place = dropPlace(start, sourceId, targetId, before);
  return place && moveFamily(start, sourceId, place, capacity);
}

describe('gatherFamilies', () => {
  const gather = (list: number[], main: (id: number) => number | null = mainOf) => gatherFamilies(list, (id) => list.find((other) => other === main(id)));

  it('puts sub-agents right after their main tab in the order they have, and leaves the others where they are', () => {
    expect(gather([21, 3, 12, 1, 4, 11, 2])).toEqual([3, 1, 12, 11, 4, 2, 21]);
  });

  it('leaves a sub-agent without its main tab in its place', () => {
    expect(gather([3, 11, 4])).toEqual([3, 11, 4]);
  });

  it('loses no tab when a main tab has a main tab, or is its own', () => {
    expect(gather([1, 2, 3], (id) => ({ 1: 1, 2: 1, 3: 2 })[id] ?? null)).toEqual([1, 2, 3]);
  });
});

describe('familyParts', () => {
  it('frames a main tab with its sub-agents and nothing else', () => {
    expect([...familyParts(singles(3, 1, 11, 12, 2, 21, 4))]).toEqual([[1, 'main'], [11, 'child'], [12, 'last'], [2, 'main'], [21, 'last']]);
  });

  it('marks a sub-agent with another tab in between, also when its main tab has no other', () => {
    expect([...familyParts(singles(1, 11, 3, 12))]).toEqual([[1, 'main'], [11, 'last'], [12, 'detached']]);
    expect([...familyParts(singles(1, 3, 11))]).toEqual([[11, 'detached']]);
  });

  it('treats a sub-agent whose main tab is closed as an ordinary tab', () => {
    expect(familyParts([{ id: 11, group: 0, main: null }, { id: 12, group: 1, main: null }]).size).toBe(0);
  });
});

describe('addToFamily', () => {
  it('opens behind the last sub-agent, before the tabs that follow', () => {
    const first = addToFamily(singles(1, 2, 3), 11, 1, 1);
    const second = addToFamily(singles(1, 11, 2, 3), 12, 1, 1);

    expect(order(first)).toEqual([1, 11, 2, 3]);
    expect(order(second)).toEqual([1, 11, 12, 2, 3]);
    expect(new Set(second.map((entry) => entry.group)).size).toBe(5);
  });

  it('fills the room in the group, and starts a group after a full one', () => {
    expect(ids(addToFamily(entries([1], [2, 3]), 11, 1, 2))).toEqual([[1, 11], [2, 3]]);
    expect(ids(addToFamily(entries([2, 1], [3]), 11, 1, 2))).toEqual([[2, 1], [11], [3]]);
  });

  it('changes the pane of no other tab, even when it cannot be next to its main tab', () => {
    expect(ids(addToFamily(entries([1, 2], [3]), 11, 1, 2))).toEqual([[1, 2], [11], [3]]);
    expect(ids(addToFamily(entries([1, 2], [3]), 11, 1, 4))).toEqual([[1, 2, 11], [3]]);
  });

  it('follows an earlier sub-agent that is away from the main tab', () => {
    expect(ids(addToFamily(entries([1, 2], [11], [3]), 12, 1, 2))).toEqual([[1, 2], [11, 12], [3]]);
  });

  it('opens at the end without its main tab', () => {
    expect(order(addToFamily(singles(2, 3), 11, 1, 1))).toEqual([2, 3, 11]);
  });
});

describe('dragging', () => {
  it('takes all sub-agents along with the main tab, also those away from it', () => {
    expect(draggedTabs(singles(1, 11, 2, 12), 1)).toEqual([1, 11, 12]);
    expect(order(drop(singles(1, 11, 12, 2, 3), 1, 2, false)!)).toEqual([2, 1, 11, 12, 3]);
    expect(order(drop(singles(1, 11, 2, 12, 3), 1, 3, false)!)).toEqual([2, 3, 1, 11, 12]);
  });

  it('puts another tab outside the family it is released in', () => {
    const start = singles(3, 1, 11, 12, 4);

    expect(order(drop(start, 4, 1, true)!)).toEqual([3, 4, 1, 11, 12]);
    expect(order(drop(start, 3, 1, false)!)).toEqual([1, 11, 12, 3, 4]);
    expect(order(drop(start, 3, 11, true)!)).toEqual([1, 11, 12, 3, 4]);
    expect(order(drop(singles(1, 11, 2, 21), 2, 11, true)!)).toEqual([1, 11, 2, 21]);
  });

  it('reorders a sub-agent only within its family', () => {
    const start = singles(1, 11, 12, 13, 2, 21);

    expect(order(drop(start, 13, 11, true)!)).toEqual([1, 13, 11, 12, 2, 21]);
    expect(order(drop(start, 13, 1, true)!)).toEqual([1, 13, 11, 12, 2, 21]);
    expect(dropPlace(start, 11, 2, true)).toBeNull();
    expect(dropPlace(start, 11, 21, false)).toBeNull();
  });

  it('has no place for a main tab inside its own family', () => {
    expect(dropPlace(singles(1, 11, 12), 1, 12, false)).toBeNull();
  });

  it('keeps the family together across groups, none larger than the panes', () => {
    const moved = drop(entries([1, 11], [12], [2, 3]), 1, 2, false, 2)!;

    expect(ids(moved)).toEqual([[2, 1], [11, 12], [3]]);
  });

  it('moves an ordinary tab as before when no sub-agent is open', () => {
    expect(order(drop(singles(1, 2, 3), 1, 3, true)!)).toEqual([2, 1, 3]);
  });
});
