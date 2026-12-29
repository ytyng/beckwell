import { expect, it } from 'vitest';
import { ruleText } from './rule-text';

it('writes the rule as in the settings file', () => {
  expect(ruleText({ toolName: 'Bash', content: 'npm run  test *' })).toBe('Bash(npm run  test *)');
  expect(ruleText({ toolName: 'WebSearch' })).toBe('WebSearch');
  expect(ruleText({ toolName: 'Bash', content: 'echo 日本語' })).toBe('Bash(echo 日本語)');
});

it('shows the characters that cannot be seen', () => {
  expect(ruleText({ toolName: 'Bash', content: 'a\nb\u200bc\u202ed\u00a0e' })).toBe('Bash(a\\u{a}b\\u{200b}c\\u{202e}d\\u{a0}e)');
});
