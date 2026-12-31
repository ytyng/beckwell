// Where to place the tab tooltip (TabTooltip.svelte) (CYBERNEURA-DEV-1533).
// The same calculation as tab-tooltip-position.ts in cyberneura/astragal (CYBERNEURA-DEV-1467). It does not depend on the DOM, so it is checked in vitest.

/** The margin between the window edge and the tooltip */
export const EDGE_MARGIN = 8;
/** How far the tip is kept from the tooltip's (rounded) corner */
export const ARROW_INSET = 12;

export type TooltipPlacement = {
  /** The tooltip's left edge (viewport px). Its top edge when it is beside the tab */
  start: number;
  /** The center of the tip (from start) */
  arrow: number;
};

/**
 * Center the tooltip on the tab along one axis (horizontal below a tab, vertical beside one), shifting it so it does not go outside the window.
 * Even when shifted, the tip moves within the tooltip so that it points at the center of the tab (within the range that avoids the rounded corners).
 */
export function placeTooltip(anchorStart: number, anchorSize: number, bubbleSize: number, viewportSize: number): TooltipPlacement {
  const anchorCenter = anchorStart + anchorSize / 2;
  const maxStart = viewportSize - EDGE_MARGIN - bubbleSize;
  // A tooltip larger than the window is aligned to the margin at the start (maxStart < EDGE_MARGIN)
  const start = Math.max(EDGE_MARGIN, Math.min(anchorCenter - bubbleSize / 2, maxStart));
  const arrowMax = Math.max(ARROW_INSET, bubbleSize - ARROW_INSET);
  const arrow = Math.max(ARROW_INSET, Math.min(anchorCenter - start, arrowMax));
  return { start, arrow };
}
