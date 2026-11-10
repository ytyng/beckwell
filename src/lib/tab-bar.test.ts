import { describe, expect, it } from 'vitest';
import { TAB_WORKING_DOT_CLASSES, tabClasses, tabHoverTitle, tabLabel, tabNumberClasses, tabSummaryTitle, tabTitle, WAITING_BADGE, WAITING_TITLE_SUFFIX } from './tab-bar';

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
    const classes = tabNumberClasses(true);
    expect(classes).toContain('rounded-full');
    expect(classes).toContain('bg-amber-400');
    expect(classes).not.toContain('text-[#666]');
  });

  it('has a dot for tabs without a number', () => {
    expect(TAB_WORKING_DOT_CLASSES).toContain('bg-amber-400');
  });
});
