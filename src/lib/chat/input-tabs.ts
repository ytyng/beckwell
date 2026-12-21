// Tabs of the chat tab's input field (CYBERNEURA-DEV-1486). Lets you switch the input field's contents, for when you are partway through
// writing the next instruction and want to answer a question about the running task first.
//
// There is still one input field (ACE): only the front tab's text is shown in ACE, and the other tabs' text is held here.
// slots[active] is a copy of the text shown in ACE, rewritten with ACE's current text when switching.

/** Maximum number of tabs (keeps tab numbers to one digit) */
export const MAX_INPUT_TABS = 9;

export type InputTabs = {
  /** Text of each tab. The front tab's (active) entry is rewritten with ACE's text at the time of switching */
  slots: string[];
  active: number;
};

export function initialInputTabs(text = ''): InputTabs {
  return { slots: [text], active: 0 };
}

/**
 * Switch to the tab at index. current is ACE's current text.
 * If the tab being left is empty and there are other tabs, close it (so tabs after sending, or opened and left unused, do not pile up;
 * this also avoids needing a close button). Show the returned text in ACE
 */
export function switchInputTab(tabs: InputTabs, current: string, index: number): InputTabs & { text: string } {
  if (index < 0 || index >= tabs.slots.length || index === tabs.active) {
    return { ...tabs, text: current };
  }
  let slots = tabs.slots.map((slot, i) => (i === tabs.active ? current : slot));
  let active = index;
  if (current.trim() === '' && slots.length > 1) {
    slots = slots.filter((_, i) => i !== tabs.active);
    if (tabs.active < index) active--;
  }
  return { slots, active, text: slots[active] };
}

/**
 * Add an empty tab at the end and switch to it. At the limit, do nothing (the returned text stays current).
 * The tab being left is not closed even if empty (otherwise pressing + on an empty tab would look like nothing happened; it is closed the next time it is left)
 */
export function addInputTab(tabs: InputTabs, current: string): InputTabs & { text: string } {
  if (tabs.slots.length >= MAX_INPUT_TABS) return { ...tabs, text: current };
  const slots = [...tabs.slots.map((slot, i) => (i === tabs.active ? current : slot)), ''];
  return { slots, active: slots.length - 1, text: '' };
}

/** Indexes (0-based) of tabs that have text. The front tab is judged by current */
export function filledInputTabs(tabs: InputTabs, current: string): number[] {
  return tabs.slots.flatMap((slot, i) => ((i === tabs.active ? current : slot).trim() ? [i] : []));
}

/**
 * Text recorded as the draft (confirmation before closing, tab restore, carry-over by Move…). The record is a single text, so
 * join the tabs that have text, in order, with blank lines (so the text of background tabs is not silently lost; reopening merges them into one tab).
 * Whitespace is only used to decide whether a tab is empty; the text is kept as-is (leading indentation is not trimmed).
 * With only one tab, return its text as-is (same as before)
 */
export function inputTabsDraft(tabs: InputTabs, current: string): string {
  if (tabs.slots.length === 1) return current;
  return filledInputTabs(tabs, current)
    .map((i) => (i === tabs.active ? current : tabs.slots[i]))
    .join('\n\n');
}
