// タブの並べ替え (タブバーのドラッグ)

/** source を target の前 (before) か後ろへ移した新しい並び。どちらかが無い・並びが変わらない時は null */
export function moveTab<T extends { id: number }>(tabs: readonly T[], sourceId: number, targetId: number, before: boolean): T[] | null {
  if (sourceId === targetId) return null;
  const source = tabs.find((tab) => tab.id === sourceId);
  if (!source || !tabs.some((tab) => tab.id === targetId)) return null;
  const rest = tabs.filter((tab) => tab.id !== sourceId);
  const index = rest.findIndex((tab) => tab.id === targetId) + (before ? 0 : 1);
  const moved = [...rest.slice(0, index), source, ...rest.slice(index)];
  return moved.every((tab, i) => tab === tabs[i]) ? null : moved;
}
