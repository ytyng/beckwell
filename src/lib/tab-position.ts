// Where the tab bar is: above the tab contents, or to their left (`tabPosition` in config.yaml).

export type TabPosition = 'top' | 'left' | 'responsive';
export const DEFAULT_TAB_POSITION: TabPosition = 'responsive';
export type TabSide = 'top' | 'left';

/** The width of the tab bar on the left */
export const LEFT_TAB_BAR_WIDTH = 200;

/** The + button beside the tabs on the top */
const NEW_TAB_BUTTON_WIDTH = 32;

/**
 * With `responsive`, the width one tab needs on the top. Tabs shrink long before the bar scrolls (it scrolls at 56px per tab, where almost
 * nothing of a name is readable), so waiting until it scrolls would be too late. At this width the first few characters of a name are left
 */
export const RESPONSIVE_TAB_WIDTH = 100;

/** The width of the dot of a sub-agent, in tabs */
export const SUBAGENT_DOT_TABS = 17 / RESPONSIVE_TAB_WIDTH;

/**
 * The side the tab bar is on. For `responsive`, it depends on the width of the window, never on the width of the tab contents:
 * that one changes with the side, so the bar could go back and forth. It returns to the top only when there is room for one more tab,
 * so that opening and closing a tab, or a small change of the window's size, does not move it each time
 */
export function tabSideFor(position: TabPosition, current: TabSide, tabCount: number, windowWidth: number): TabSide {
  if (position !== 'responsive') return position;
  const fits = Math.floor((windowWidth - NEW_TAB_BUTTON_WIDTH) / RESPONSIVE_TAB_WIDTH);
  return tabCount > (current === 'left' ? fits - 1 : fits) ? 'left' : 'top';
}
