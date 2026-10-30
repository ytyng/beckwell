import type { ISearchOptions } from '@xterm/addon-search';

// サブターミナルの中の検索 (Cmd+F)。xterm の addon-search を使う。
// ここにはキーの判定・件数の表示・検索の設定だけを置き、vitest で確かめる (SideTerminal は Tauri に依存していて mount できない)

// 強調する一致の上限。これを超えると addon は今の一致の位置を -1 で返すので、件数は「上限+」としか言えない
export const TERMINAL_FIND_HIGHLIGHT_LIMIT = 1000;

// 色は #RRGGBB でなければならない (addon の制約)。オーバービュールーラーは使っていないが、型の上で必須
export const TERMINAL_FIND_OPTIONS: ISearchOptions = {
  decorations: {
    matchBackground: '#5a4a14',
    activeMatchBackground: '#c77d00',
    matchOverviewRuler: '#ffd23f',
    activeMatchColorOverviewRuler: '#ff9f0a',
  },
};

export type FindKeyAction = 'open' | 'next' | 'previous';

// Cmd+F (macOS 以外は Ctrl+F) で開き、Cmd+G / Cmd+Shift+G で次 / 前へ (ChatTab の会話の検索と同じキー)。
// G は検索バーが開いている時だけ拾う (閉じている時はターミナルのアプリに渡す)
export function findKeyAction(
  event: Pick<KeyboardEvent, 'key' | 'metaKey' | 'ctrlKey' | 'altKey' | 'shiftKey'>,
  isMac: boolean,
  findOpen: boolean,
): FindKeyAction | null {
  if (event.altKey) return null;
  if (isMac ? !event.metaKey || event.ctrlKey : !event.ctrlKey || event.metaKey) return null;
  const key = event.key.toLowerCase();
  if (key === 'f' && !event.shiftKey) return 'open';
  if (key === 'g' && findOpen) return event.shiftKey ? 'previous' : 'next';
  return null;
}

// 件数の表示。index は addon の resultIndex (今の一致が上限より後ろだと -1)
export function formatFindCount(query: string, index: number, total: number): string {
  if (!query) return '';
  if (total >= TERMINAL_FIND_HIGHLIGHT_LIMIT && index < 0) return `${TERMINAL_FIND_HIGHLIGHT_LIMIT}+`;
  if (total === 0) return '0/0';
  const suffix = total >= TERMINAL_FIND_HIGHLIGHT_LIMIT ? '+' : '';
  return `${index >= 0 ? index + 1 : 0}/${total}${suffix}`;
}

// 開いた時に検索語にする選択。1 行のものだけ (複数行の選択は検索語にならない)
export function initialFindQuery(selection: string): string | null {
  return selection && !selection.includes('\n') ? selection : null;
}
