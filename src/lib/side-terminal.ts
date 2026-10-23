// チャットタブの横に開くターミナルの、ウィンドウの広げ方と幅の計算。
// ウィンドウの位置と大きさ、画面の作業領域は物理ピクセル、区画の幅は論理ピクセル (CSS の px)
export type Rect = { x: number; y: number; width: number; height: number };

export type SidePlan =
  // ウィンドウを window に広げ、増えたぶんをターミナルの区画にする
  | { kind: 'widen'; window: Rect; paneWidth: number }
  // ウィンドウの大きさは変えず、今の中身を分ける
  | { kind: 'split'; paneWidth: number };

// 広げずに分ける時の区画の幅 (中身とサブターミナルを 2:1 にする。広げる時も、中身の半分を足すので 2:1 になる)
export function splitPaneWidth(contentWidth: number): number {
  return Math.floor(contentWidth / 3);
}

// 広げる幅の下限。これより狭くしか広げられない時は、広げずに分ける
export const MIN_PANE_WIDTH = 400;
const MIN_CHAT_WIDTH = 320;
const MIN_DRAGGED_PANE_WIDTH = 200;

// 広げる幅は今の中身の幅の半分 (MIN_PANE_WIDTH 以上)。右の空きで足りなければ、左の空きの分だけウィンドウを左へずらす
export function planSidePane(window: Rect, workArea: Rect, contentWidth: number, scale: number): SidePlan {
  const roomRight = Math.max(0, workArea.x + workArea.width - (window.x + window.width));
  const roomLeft = Math.max(0, window.x - workArea.x);
  const desired = Math.max(MIN_PANE_WIDTH, contentWidth / 2);
  const widen = Math.min(Math.round(desired * scale), roomRight + roomLeft);
  if (widen < MIN_PANE_WIDTH * scale) {
    return { kind: 'split', paneWidth: splitPaneWidth(contentWidth) };
  }
  return {
    kind: 'widen',
    window: { x: window.x - Math.max(0, widen - roomRight), y: window.y, width: window.width + widen, height: window.height },
    paneWidth: Math.floor(widen / scale),
  };
}

// 広げたウィンドウを、ターミナルを閉じた時に戻す先。利用者が大きさを変えていれば戻さない (null)。
// 動かしただけなら、動かした分はそのままにする
export function restoredWindow(original: Rect, applied: Rect, current: Rect): Rect | null {
  if (Math.abs(current.width - applied.width) > 1 || Math.abs(current.height - applied.height) > 1) return null;
  return {
    x: current.x + (original.x - applied.x),
    y: current.y + (original.y - applied.y),
    width: original.width,
    height: original.height,
  };
}

// 境をドラッグした時の区画の幅。チャットにも区画にも最低限の幅を残す
export function clampPaneWidth(width: number, containerWidth: number): number {
  const max = Math.max(MIN_DRAGGED_PANE_WIDTH, containerWidth - MIN_CHAT_WIDTH);
  return Math.round(Math.min(max, Math.max(MIN_DRAGGED_PANE_WIDTH, width)));
}
