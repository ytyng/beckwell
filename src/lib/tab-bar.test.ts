import { describe, expect, it } from 'vitest';
// @ts-expect-error node:fs の型 (@types/node) は入れていない。テストは node で動く
import { readFileSync } from 'node:fs';
import { normalizeUserSummary, normalizeUserTitle, TAB_WORKING_DOT_CLASSES, TAB_WORKING_INDICATOR_CLASS, tabClasses, tabHoverTitle, tabLabel, tabNameOverride, tabNumberClasses, tabSummaryOverride, tabSummaryTitle, tabTitle, USER_SUMMARY_MAX_LENGTH, USER_TITLE_MAX_LENGTH, WAITING_BADGE, WAITING_TITLE_SUFFIX } from './tab-bar';

describe('tabClasses', () => {
  it('keeps the plain colours when nothing is waiting', () => {
    expect(tabClasses(true, false)).toBe('text-[#e5e5e5]');
    expect(tabClasses(false, false)).toContain('text-[#8a8a8a]');
  });

  it('turns amber while the tab waits for the user, in front and behind', () => {
    expect(tabClasses(true, true)).toContain('text-[#e3b341]');
    expect(tabClasses(false, true)).toContain('text-[#e3b341]');
    // 裏のタブは背景も変える (文字色だけだと、ほかのタブの灰色と並んで埋もれる)
    expect(tabClasses(false, true)).toContain('bg-[#2a2410]');
    expect(tabClasses(true, true)).not.toContain('text-[#8a8a8a]');
  });
});

describe('tabTitle / badge', () => {
  it('appends the reason to the hover text only while waiting', () => {
    expect(tabTitle('nereid: workspace', false)).toBe('nereid: workspace');
    expect(tabTitle('nereid: workspace', true)).toBe(`nereid: workspace${WAITING_TITLE_SUFFIX}`);
  });

  it('has a one-character badge', () => {
    expect(WAITING_BADGE).toHaveLength(1);
  });
});

describe('tabLabel / tabHoverTitle (avatar)', () => {
  it('replaces the target name with the avatar only when there is one', () => {
    expect(tabLabel('york: workspace', 'york', false)).toBe('york: workspace');
    expect(tabLabel('york: workspace', 'york', true)).toBe('workspace');
    expect(tabLabel('york', 'york', true)).toBe('');
    // 名前が一致するだけの別の題は削らない
    expect(tabLabel('yorkshire: x', 'york', true)).toBe('yorkshire: x');
    expect(tabLabel('user@host: ~', 'york', true)).toBe('user@host: ~');
  });

  it('keeps the target name in the hover text', () => {
    expect(tabHoverTitle('york: workspace', 'york', true)).toBe('york: workspace');
    expect(tabHoverTitle('york', 'york', true)).toBe('york');
    expect(tabHoverTitle('user@host: ~', 'york', true)).toBe('york: user@host: ~');
    expect(tabHoverTitle('user@host: ~', 'york', false)).toBe('user@host: ~');
  });
});

describe('tabSummaryTitle', () => {
  it('adds the summary under the hover text only when there is one', () => {
    expect(tabSummaryTitle('Chat 1', undefined)).toBe('Chat 1');
    expect(tabSummaryTitle('Chat 1', '')).toBe('Chat 1');
    expect(tabSummaryTitle('Chat 1', 'Fixing the build.')).toBe('Chat 1\n\nFixing the build.');
  });
});

describe('tabNumberClasses (working indicator)', () => {
  it('keeps the plain grey number while idle', () => {
    expect(tabNumberClasses(false)).toBe('text-[10px] text-[#666]');
  });

  it('puts the number on a yellow circle while working', () => {
    const classes = tabNumberClasses(true).split(' ');
    // 丸そのものは app.css の .tab-working-indicator が擬似要素で描き、脈打たせる (CYBERNEURA-DEV-1485)
    expect(classes).toContain(TAB_WORKING_INDICATOR_CLASS);
    expect(classes).toContain('w-3.5');
    expect(classes).not.toContain('text-[#666]');
  });

  it('keeps the animated circle off idle numbers', () => {
    expect(tabNumberClasses(false).split(' ')).not.toContain(TAB_WORKING_INDICATOR_CLASS);
  });

  it('has an animated dot for tabs without a number', () => {
    expect(TAB_WORKING_DOT_CLASSES.split(' ')).toContain(TAB_WORKING_INDICATOR_CLASS);
  });

  it('defines the indicator animation in app.css, with a reduced-motion fallback', () => {
    // vitest は CSS の import を空にするので、ファイルを直接読む
    const css = readFileSync(new URL('../app.css', import.meta.url), 'utf8');
    // `from` 以降でセレクターを含むルールの中身を全部つなげて返す (共通部分を並べて書いたルールも拾う)
    const rule = (from: number, selector: string) => {
      let body = '';
      for (let at = css.indexOf(`${selector}`, from); at >= 0; at = css.indexOf(`${selector}`, at + 1)) {
        const open = css.indexOf('{', at);
        body += css.slice(open, css.indexOf('}', open));
      }
      expect(body).not.toBe('');
      return body;
    };
    const cls = `.${TAB_WORKING_INDICATOR_CLASS}`;
    expect(rule(0, `${cls}::before`)).toMatch(/animation: tab-working-pulse /);
    expect(rule(0, `${cls}::after`)).toMatch(/animation: tab-working-ripple /);
    expect(css).toContain('@keyframes tab-working-pulse');
    expect(css).toContain('@keyframes tab-working-ripple');

    const reduced = css.indexOf('@media (prefers-reduced-motion: reduce)');
    expect(reduced).toBeGreaterThanOrEqual(0);
    expect(rule(reduced, `${cls}::before`)).toContain('animation: none');
    expect(rule(reduced, `${cls}::after`)).toContain('animation: none');
  });
});

describe('user tab titles (CYBERNEURA-DEV-1512)', () => {
  it('trims and collapses whitespace and control characters', () => {
    expect(normalizeUserTitle('  my  tab \n name\t')).toBe('my tab name');
    expect(normalizeUserTitle('a\u0007b')).toBe('a b');
  });

  it('treats an empty or blank name as removing the name', () => {
    expect(normalizeUserTitle('')).toBeUndefined();
    expect(normalizeUserTitle('  \n ')).toBeUndefined();
  });

  it('caps the length without splitting surrogate pairs', () => {
    const long = '😀'.repeat(USER_TITLE_MAX_LENGTH + 10);
    const result = normalizeUserTitle(long)!;
    expect(Array.from(result)).toHaveLength(USER_TITLE_MAX_LENGTH);
    expect(result).toBe('😀'.repeat(USER_TITLE_MAX_LENGTH));
  });

  it('prefers the user name over the generated one', () => {
    expect(tabNameOverride('mine', 'auto')).toBe('mine');
    expect(tabNameOverride(undefined, 'auto')).toBe('auto');
    expect(tabNameOverride(undefined, undefined)).toBeUndefined();
  });
});

describe('user tab summaries (--summary)', () => {
  it('makes one line out of a multi-line summary', () => {
    // Arrange
    const input = '  Daily report\n\tfor the  sales team \u0007';

    // Act
    const summary = normalizeUserSummary(input);

    // Assert
    expect(summary).toBe('Daily report for the sales team');
  });

  it('treats a blank summary as not given', () => {
    expect(normalizeUserSummary('')).toBeUndefined();
    expect(normalizeUserSummary(' \n ')).toBeUndefined();
  });

  it('caps the length at its own limit, not at the limit of a title', () => {
    // Arrange
    const long = '😀'.repeat(USER_SUMMARY_MAX_LENGTH + 10);
    const longerThanTitle = 'a'.repeat(USER_TITLE_MAX_LENGTH + 1);

    // Act
    const capped = normalizeUserSummary(long)!;
    const kept = normalizeUserSummary(longerThanTitle);

    // Assert
    expect(Array.from(capped)).toHaveLength(USER_SUMMARY_MAX_LENGTH);
    expect(kept).toBe(longerThanTitle);
  });

  it('shows the given summary instead of the generated one', () => {
    expect(tabSummaryOverride('given', 'generated')).toBe('given');
    expect(tabSummaryOverride(undefined, 'generated')).toBe('generated');
    expect(tabSummaryOverride(undefined, undefined)).toBeUndefined();
  });
});
