// The text of a permission rule that is about to be saved (CYBERNEURA-DEV-1710). What the user reads must be what is saved, so
// characters that cannot be seen, or that reorder the text around them, are written as their code
import type { PermissionSuggestion } from '$ai-chat/types.ts';

// \p{C}: controls (line breaks too), zero-width and bidirectional ones. \p{Z}: every separator except the normal space
const UNSEEN = /[\p{C}\p{Z}\u115f\u1160\u3164\uffa0\ufe00-\ufe0f]/gu;

/** Text the user is about to allow. lines keeps line breaks and tabs, which can be seen in a block of text */
export function visibleText(text: string, lines = false): string {
  return text.replace(UNSEEN, (char) => (char === ' ' || (lines && (char === '\n' || char === '\t')) ? char : `\\u{${char.codePointAt(0)!.toString(16)}}`));
}

export function ruleText(rule: PermissionSuggestion['rules'][number]): string {
  const text = rule.content === undefined ? rule.toolName : `${rule.toolName}(${rule.content})`;
  return visibleText(text);
}
