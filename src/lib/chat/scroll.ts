// 会話の末尾を読んでいるかどうか (CYBERNEURA-DEV-1116)。
//
// 新しい項目やストリーミングの描画で末尾へ送るのは、利用者が末尾を読んでいる時だけにする。
// 履歴の途中へ戻って読んでいる間に引き戻されないように、見えている範囲の下端が
// 内容全体の下部 5% に入っている時だけ「末尾を読んでいる」とみなす。
export const FOLLOW_BOTTOM_RATIO = 0.05;

export interface ScrollMetrics {
  scrollTop: number;
  scrollHeight: number;
  clientHeight: number;
}

export function isNearBottom({ scrollTop, scrollHeight, clientHeight }: ScrollMetrics, ratio = FOLLOW_BOTTOM_RATIO): boolean {
  const distance = scrollHeight - clientHeight - scrollTop;
  // 高解像度の画面では scrollTop が小数になり、末尾でも 1px 未満の差が残る
  return distance <= Math.max(scrollHeight * ratio, 1);
}
