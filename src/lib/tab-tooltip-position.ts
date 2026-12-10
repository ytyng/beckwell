// タブの吹き出し (TabTooltip.svelte) を置く位置 (CYBERNEURA-DEV-1533)。
// cyberneura/astragal の tab-tooltip-position.ts (CYBERNEURA-DEV-1467) と同じ計算。DOM に依存しないので vitest で確かめる。

/** ウィンドウの端と吹き出しの間の余白 */
export const EDGE_MARGIN = 8;
/** 上向きのツノを吹き出しの角 (角丸) からどれだけ離すか */
export const ARROW_INSET = 12;

export type TooltipPlacement = {
  /** 吹き出しの左端 (viewport の px) */
  left: number;
  /** ツノの中心 (吹き出しの左端から) */
  arrowX: number;
};

/**
 * 吹き出しをタブの中央の下に置き、ウィンドウからはみ出さないよう横にずらす。ずらした時もツノは
 * タブの中央を指すよう吹き出しの中で動かす (角丸にかからない範囲で)。
 */
export function placeTooltip(anchorLeft: number, anchorWidth: number, bubbleWidth: number, viewportWidth: number): TooltipPlacement {
  const anchorCenter = anchorLeft + anchorWidth / 2;
  const maxLeft = viewportWidth - EDGE_MARGIN - bubbleWidth;
  // ウィンドウより広い吹き出しは左の余白に寄せる (maxLeft < EDGE_MARGIN)
  const left = Math.max(EDGE_MARGIN, Math.min(anchorCenter - bubbleWidth / 2, maxLeft));
  const arrowMax = Math.max(ARROW_INSET, bubbleWidth - ARROW_INSET);
  const arrowX = Math.max(ARROW_INSET, Math.min(anchorCenter - left, arrowMax));
  return { left, arrowX };
}
