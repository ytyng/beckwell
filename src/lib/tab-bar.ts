import type { AgentState } from '$lib/chat/waiting';

// The parts of the tab bar's look that change with state (CYBERNEURA-DEV-1105).
//
// These are functions that only build strings, so they can be tested without mocking Tauri's IPC. Tab colors have 3 levels: front / background / waiting for the user's reply. Waiting for a reply is the same red in front or in the background,
// so that the tab bar shows that a background tab is waiting for Allow / Deny.

/** The badge text shown on a tab waiting for a reply. Used together with the description in the `title` attribute */
export const WAITING_BADGE = '!';
export const WAITING_TITLE_SUFFIX = ' — waiting for your input';

/**
 * The text color and background classes for one tab.
 *
 * Write class names as complete strings (Tailwind scans the source as text, so if they are built like `text-[${color}]`
 * no CSS is generated). It is not amber because the yellow dot means "the agent is working".
 */
export function tabClasses(active: boolean, waiting: boolean, highlighted = active): string {
  if (waiting) {
    return active ? 'text-[#ff8a80]' : 'text-[#ff8a80] bg-[#331416] hover:bg-[#40191c]';
  }
  if (active) return 'text-white';
  return highlighted ? 'text-[#c0b0a4]' : 'text-[#8a8a8a] hover:text-[#c5c5c5] hover:bg-[#1d1d1d]';
}

/** The background of the front tab, and of the dots beside it. Lighter than the contents (TERMINAL_BG_COLOR), to stand out from the bar (#141414) */
export const ACTIVE_TAB_BG_COLOR = '#56341a';

/** The `title` attribute (the description shown on hover). When waiting for a reply, add a note saying so */
export function tabTitle(title: string, waiting: boolean): string {
  return waiting ? `${title}${WAITING_TITLE_SUFFIX}` : title;
}

// Target avatars (CYBERNEURA-DEV-1146). On tabs for a target that has an avatar, the target name at the start of the title
// is replaced with the avatar. The name stays in the description shown on hover (the `title` attribute)

/** The text shown on the tab. When an avatar is shown, drop the leading `<target>: ` (empty if the title is only the target name) */
export function tabLabel(title: string, target: string, hasAvatar: boolean): string {
  if (!hasAvatar) return title;
  if (title === target) return '';
  const prefix = `${target}: `;
  return title.startsWith(prefix) ? title.slice(prefix.length) : title;
}

/**
 * The title used in the hover description of a tab that shows an avatar. If it does not contain the target name, add it in front
 * (on terminal tabs it is replaced by the title the shell sets, and the target name can disappear)
 */
export function tabHoverTitle(title: string, target: string, hasAvatar: boolean): string {
  if (!hasAvatar || title === target || title.startsWith(`${target}: `)) return title;
  return `${target}: ${title}`;
}

// Tab names and summaries (CYBERNEURA-DEV-1198). When the summary is set to show on hover (tabSummary.display: tooltip),
// add the summary from the second line of the hover description onward

/** The hover description. If there is a summary, add it after a blank line */
export function tabSummaryTitle(title: string, summary: string | undefined): string {
  return summary ? `${title}\n\n${summary}` : title;
}

// The tab number indicator. It shows the state of a chat tab's agent with a dot behind the number:
// yellow while working (pulsing), red while waiting for a reply (blinking), green while waiting for instructions (still),
// light blue instead of green while tasks run in the background.
// The moving dots are drawn by app.css with pseudo-elements. The number text does not move (it would be hard to read)

/** The dot class while working (app.css) */
export const TAB_WORKING_INDICATOR_CLASS = 'tab-working-indicator';
/** The dot class while waiting for a reply (app.css) */
export const TAB_ANSWER_INDICATOR_CLASS = 'tab-answer-indicator';

/** What the dot shows: the agent's state, or that it waits for instructions while its background tasks run (CYBERNEURA-DEV-1776) */
export type IndicatorState = AgentState | 'background';

/** The state the dot shows. Working and waiting for a reply come first: they are about the agent itself */
export function indicatorState(state: AgentState | undefined, backgroundTasks: number): IndicatorState | undefined {
  return state === 'needs-prompt' && backgroundTasks > 0 ? 'background' : state;
}

// Only the waiting-for-reply state uses white text, so that it stays readable while the dot fades and the dark background shows through
const TAB_INDICATORS: Record<Exclude<IndicatorState, 'stopped'>, { circle: string; text: string; label: string }> = {
  working: { circle: TAB_WORKING_INDICATOR_CLASS, text: 'text-[#141414]', label: 'working' },
  'needs-answer': { circle: TAB_ANSWER_INDICATOR_CLASS, text: 'text-white', label: 'waiting for your answer' },
  'needs-prompt': { circle: 'rounded-full bg-[#3fb950]', text: 'text-[#141414]', label: 'ready for your next prompt' },
  background: { circle: 'rounded-full bg-[#5cc8f2]', text: 'text-[#141414]', label: 'ready for your next prompt, background tasks running' },
};

const indicatorOf = (state: IndicatorState | undefined) => (state && state !== 'stopped' ? TAB_INDICATORS[state] : undefined);

/** The class of the tab number (1–9). When no dot is shown (stopped, or not a chat tab), only gray text */
export function tabNumberClasses(state: IndicatorState | undefined, highlighted = false): string {
  const indicator = indicatorOf(state);
  return indicator
    ? `${indicator.circle} inline-flex items-center justify-center w-3.5 h-3.5 ${indicator.text} text-[9px] font-bold leading-none`
    : `text-[10px] ${highlighted ? 'text-[#c0b0a4]' : 'text-[#666]'}`;
}

/** The dot class shown on tabs without a number (the 10th and later). undefined when none is shown */
export function tabDotClasses(state: IndicatorState | undefined): string | undefined {
  const indicator = indicatorOf(state);
  return indicator && `${indicator.circle} w-2 h-2`;
}

/**
 * The dot that stands for a sub-agent, after the name of its main tab. About 80% of the dot behind a tab number (w-3.5).
 * Unlike the tab number's, it is also shown while the agent is not running (gray), because it is the whole tab.
 * The ring marks the front tab, and more dimly a tab shown in another pane
 */
export function subagentDotClasses(state: IndicatorState | undefined, shown: 'front' | 'pane' | 'behind'): string {
  const ring = { front: 'shadow-[0_0_0_1.5px_#141414,0_0_0_3px_#e5e5e5]', pane: 'shadow-[0_0_0_1.5px_#141414,0_0_0_3px_#a0a0a0]', behind: '' }[shown];
  return `${indicatorOf(state)?.circle ?? 'bg-[#8a8a8a]'} rounded-full inline-flex items-center justify-center w-[11px] h-[11px] text-white text-[8px] font-bold leading-none ${ring}`;
}

/** Text read aloud for what the dot means. undefined when no dot is shown */
export function tabIndicatorLabel(state: IndicatorState | undefined): string | undefined {
  return indicatorOf(state)?.label;
}

// Tab names set by the user (CYBERNEURA-DEV-1512). Double-clicking a tab lets the user type a name.
// The name set by the user (`TabInfo.userTitle`) is shown in preference to the LLM tab name (`autoTitle`) and the title set by the shell or agent (`title`),
// and is not replaced when those change. Clearing it goes back to the automatic name

/** The maximum length of a name set by the user (in characters. The tab width is cut by max-w, so this is a guard on the stored value) */
export const USER_TITLE_MAX_LENGTH = 100;

/**
 * Turn the entered name into the form to store. Trim surrounding whitespace, turn control characters such as line breaks and tabs, and runs of whitespace, into a single space,
 * and cut it at the limit (counted per character so that surrogate pairs are not split). undefined if it becomes empty (remove the name)
 */
export function normalizeUserTitle(input: string): string | undefined {
  return normalizeOneLine(input, USER_TITLE_MAX_LENGTH);
}

function normalizeOneLine(input: string, maxLength: number): string | undefined {
  // eslint-disable-next-line no-control-regex
  const cleaned = input.replace(/[\u0000-\u001f\u007f\s]+/gu, ' ').trim();
  if (!cleaned) return undefined;
  return Array.from(cleaned).slice(0, maxLength).join('').trimEnd();
}

/** The name shown on the tab bar. User-set name > LLM-set name. undefined if neither exists (the caller builds one from the title) */
export function tabNameOverride(userTitle: string | undefined, autoTitle: string | undefined): string | undefined {
  return userTitle ?? autoTitle;
}

// A summary given by the user. Set with `--summary` on the command line (`TabInfo.userSummary`). Like the name, it is shown in preference to the LLM summary (`summary`),
// and is not replaced when the LLM summary changes. There is no way to change or remove it from the UI (it stays until the tab is closed)

/** The maximum length of a summary given by the user (in characters. LLM summaries are about 200 characters. This is a guard on the stored value) */
export const USER_SUMMARY_MAX_LENGTH = 500;

/** Turn the given summary into the form to store (like the name, make it one line and cut it at the limit). undefined if it becomes empty */
export function normalizeUserSummary(input: string): string | undefined {
  return normalizeOneLine(input, USER_SUMMARY_MAX_LENGTH);
}

/** The summary shown on screen. User-given summary > LLM summary */
export function tabSummaryOverride(userSummary: string | undefined, summary: string | undefined): string | undefined {
  return userSummary ?? summary;
}
