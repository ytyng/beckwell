// Sub-agent tabs inside their main tab in the tab bar: the order of the tabs and which sub-agents are dots. Touches neither the DOM nor Tauri.
// A family is a main tab and the sub-agents it started (one level: a sub-agent cannot start others). `main` is the ID of the open main tab;
// a sub-agent whose main tab is gone has null and is an ordinary tab here.
// The rules of the panes (pane-layout.ts) win over this order, so while split a sub-agent can be away from its family
import { groupsOf, moveInGroups, unusedKey, type GroupEntry } from './pane-layout';

export type FamilyEntry = GroupEntry & { main: number | null };

/** main: a main tab with its sub-agents right after it. child, last: those sub-agents, shown as dots. detached: a sub-agent away from its main tab */
export type FamilyPart = 'main' | 'child' | 'last' | 'detached';

/** Puts each sub-agent right after its main tab, in the order they have now. mainOf returns an item of the same list */
export function gatherFamilies<T>(items: readonly T[], mainOf: (item: T) => T | undefined): T[] {
  const children = new Map<T, T[]>();
  const rest: T[] = [];
  for (const item of items) {
    const main = mainOf(item);
    // A main tab that has a main tab itself (a broken tabs.json) must not make its sub-agents disappear
    if (main === undefined || mainOf(main) !== undefined) rest.push(item);
    else children.set(main, [...(children.get(main) ?? []), item]);
  }
  return rest.flatMap((item) => [item, ...(children.get(item) ?? [])]);
}

/** The main tab and the sub-agents that follow it without a gap */
function familyRun(entries: readonly FamilyEntry[], mainId: number): number[] {
  const start = entries.findIndex((entry) => entry.id === mainId);
  if (start === -1) return [];
  let end = start + 1;
  while (entries[end]?.main === mainId) end++;
  return entries.slice(start, end).map((entry) => entry.id);
}

/** What each tab is in its family. Ordinary tabs and main tabs without a sub-agent behind them have no entry */
export function familyParts(entries: readonly FamilyEntry[]): Map<number, FamilyPart> {
  const parts = new Map<number, FamilyPart>();
  for (const { id, main } of entries) {
    if (main !== null) {
      if (!parts.has(id)) parts.set(id, 'detached');
      continue;
    }
    const run = familyRun(entries, id);
    if (run.length > 1) run.forEach((member, index) => parts.set(member, index === 0 ? 'main' : index === run.length - 1 ? 'last' : 'child'));
  }
  return parts;
}

/**
 * Adds a sub-agent behind the last tab of its family. No tab on screen changes its pane, because the user may be working in it:
 * a full group gets a new group after it, and when another tab follows in the same group, the new one goes to the end of the group
 */
export function addToFamily(entries: readonly FamilyEntry[], id: number, mainId: number, capacity: number): GroupEntry[] {
  const last = entries.findLast((entry) => entry.id === mainId || entry.main === mainId);
  const group = last && groupsOf(entries).find(({ key }) => key === last.group);
  const added = { id, group: group && group.ids.length < capacity ? group.key : unusedKey(entries) };
  const at = group ? entries.findIndex((entry) => entry.id === group.ids.at(-1)) + 1 : entries.length;
  return [...entries.slice(0, at), added, ...entries.slice(at)].map((entry) => ({ id: entry.id, group: entry.group }));
}

/** The tabs that a drag of this tab moves: a main tab takes all its sub-agents along */
export function draggedTabs(entries: readonly FamilyEntry[], sourceId: number): number[] {
  return [sourceId, ...entries.filter((entry) => entry.main === sourceId).map((entry) => entry.id)];
}

export type DropPlace = { id: number; before: boolean };

/**
 * Where a tab released on target goes. A sub-agent stays in its family (null elsewhere); any other tab stays outside the families of others,
 * so on one it goes before the main tab or after the last sub-agent
 */
export function dropPlace(entries: readonly FamilyEntry[], sourceId: number, targetId: number, before: boolean): DropPlace | null {
  const source = entries.find((entry) => entry.id === sourceId);
  const target = entries.find((entry) => entry.id === targetId);
  if (!source || !target) return null;
  if (sourceId === targetId) return { id: targetId, before };
  if (source.main !== null) {
    if (targetId === source.main) return { id: targetId, before: false };
    return target.main === source.main ? { id: targetId, before } : null;
  }
  if (target.main === sourceId) return null;
  const run = familyRun(entries, target.main ?? targetId);
  // A detached sub-agent is not among the dots of its family
  if (!run.includes(targetId)) return { id: targetId, before };
  return before && targetId === run[0] ? { id: targetId, before } : { id: run[run.length - 1], before: false };
}

/** Moves a tab, with its sub-agents, to a place from dropPlace. null when nothing changes */
export function moveFamily(entries: readonly FamilyEntry[], sourceId: number, place: DropPlace, capacity: number): GroupEntry[] | null {
  return moveInGroups(entries, draggedTabs(entries, sourceId), place.id, place.before, capacity);
}
