import type { ISearchOptions } from '@xterm/addon-search';

// Search inside the sub-terminal (Cmd+F). Uses xterm's addon-search.
// Only the key checks, the count display and the search options live here, checked in vitest (SideTerminal depends on Tauri and cannot be mounted)

// The maximum number of matches to highlight. Beyond this the addon returns -1 for the current match's position, so the count can only be shown as "limit+"
export const TERMINAL_FIND_HIGHLIGHT_LIMIT = 1000;

// Colors must be #RRGGBB (an addon restriction). The overview ruler is not used, but it is required by the type
export const TERMINAL_FIND_OPTIONS: ISearchOptions = {
  decorations: {
    matchBackground: '#5a4a14',
    activeMatchBackground: '#c77d00',
    matchOverviewRuler: '#ffd23f',
    activeMatchColorOverviewRuler: '#ff9f0a',
  },
};

export type FindKeyAction = 'open' | 'next' | 'previous';

// Opens with Cmd+F (Ctrl+F outside macOS); Cmd+G / Cmd+Shift+G go to the next / previous match (the same keys as ChatTab's conversation search).
// G is only caught while the search bar is open (when it is closed, it is passed to the app in the terminal)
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

// The count display. index is the addon's resultIndex (-1 if the current match is past the limit)
export function formatFindCount(query: string, index: number, total: number): string {
  if (!query) return '';
  if (total >= TERMINAL_FIND_HIGHLIGHT_LIMIT && index < 0) return `${TERMINAL_FIND_HIGHLIGHT_LIMIT}+`;
  if (total === 0) return '0/0';
  const suffix = total >= TERMINAL_FIND_HIGHLIGHT_LIMIT ? '+' : '';
  return `${index >= 0 ? index + 1 : 0}/${total}${suffix}`;
}

// The selection used as the search term when opening. Only single-line ones (a multi-line selection does not become the search term)
export function initialFindQuery(selection: string): string | null {
  return selection && !selection.includes('\n') ? selection : null;
}
