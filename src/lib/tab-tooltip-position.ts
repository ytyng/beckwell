// Where to place the tab tooltip (TabTooltip.svelte) (CYBERNEURA-DEV-1533).
// The same calculation as tab-tooltip-position.ts in cyberneura/astragal (CYBERNEURA-DEV-1467). It does not depend on the DOM, so it is checked in vitest.

/** The margin between the window edge and the tooltip */
export const EDGE_MARGIN = 8;
/** How far the upward tip is kept from the tooltip's (rounded) corner */
export const ARROW_INSET = 12;

export type TooltipPlacement = {
  /** The tooltip's left edge (viewport px) */
  left: number;
  /** The center of the tip (from the tooltip's left edge) */
  arrowX: number;
};

/**
 * Place the tooltip below the center of the tab, shifting it sideways so it does not go outside the window. Even when shifted, the tip
 * moves within the tooltip so that it points at the center of the tab (within the range that avoids the rounded corners).
 */
export function placeTooltip(anchorLeft: number, anchorWidth: number, bubbleWidth: number, viewportWidth: number): TooltipPlacement {
  const anchorCenter = anchorLeft + anchorWidth / 2;
  const maxLeft = viewportWidth - EDGE_MARGIN - bubbleWidth;
  // A tooltip wider than the window is aligned to the left margin (maxLeft < EDGE_MARGIN)
  const left = Math.max(EDGE_MARGIN, Math.min(anchorCenter - bubbleWidth / 2, maxLeft));
  const arrowMax = Math.max(ARROW_INSET, bubbleWidth - ARROW_INSET);
  const arrowX = Math.max(ARROW_INSET, Math.min(anchorCenter - left, arrowMax));
  return { left, arrowX };
}
