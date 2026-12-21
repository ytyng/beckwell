// Reordering tabs (dragging in the tab bar)

/** The new order with source moved before (before) or after target. null if either is missing or the order does not change */
export function moveTab<T extends { id: number }>(tabs: readonly T[], sourceId: number, targetId: number, before: boolean): T[] | null {
  if (sourceId === targetId) return null;
  const source = tabs.find((tab) => tab.id === sourceId);
  if (!source || !tabs.some((tab) => tab.id === targetId)) return null;
  const rest = tabs.filter((tab) => tab.id !== sourceId);
  const index = rest.findIndex((tab) => tab.id === targetId) + (before ? 0 : 1);
  const moved = [...rest.slice(0, index), source, ...rest.slice(index)];
  return moved.every((tab, i) => tab === tabs[i]) ? null : moved;
}
