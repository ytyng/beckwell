import { describe, expect, it } from 'vitest';
import { addInputTab, filledInputTabs, initialInputTabs, inputTabsDraft, MAX_INPUT_TABS, switchInputTab } from './input-tabs';

describe('input tabs', () => {
  it('adds an empty tab and keeps what was typed in the first one', () => {
    // Act
    const next = addInputTab(initialInputTabs(), 'next task');

    // Assert
    expect(next).toEqual({ slots: ['next task', ''], active: 1, text: '' });
  });

  it('switches back and forth without losing either text', () => {
    // Arrange
    const added = addInputTab(initialInputTabs(), 'next task');

    // Act
    const back = switchInputTab(added, 'answer', 0);
    const again = switchInputTab(back, 'next task, edited', 1);

    // Assert
    expect(back).toEqual({ slots: ['next task', 'answer'], active: 0, text: 'next task' });
    expect(again).toEqual({ slots: ['next task, edited', 'answer'], active: 1, text: 'answer' });
  });

  it('closes the tab it leaves when that tab is empty (sent, or opened and unused)', () => {
    // Arrange: the answer in tab 2 was sent, so the editor is empty
    const tabs = { slots: ['next task', 'answer'], active: 1 };

    // Act
    const back = switchInputTab(tabs, '', 0);

    // Assert
    expect(back).toEqual({ slots: ['next task'], active: 0, text: 'next task' });
  });

  it('keeps the index right when an empty tab before the target closes', () => {
    // Act
    const next = switchInputTab({ slots: ['', 'b', 'c'], active: 0 }, '  ', 2);

    // Assert
    expect(next).toEqual({ slots: ['b', 'c'], active: 1, text: 'c' });
  });

  it('never closes the last tab and ignores switching to the same or a missing tab', () => {
    const one = initialInputTabs();
    expect(addInputTab(one, '').slots).toEqual(['', '']);
    expect(switchInputTab({ slots: ['a', 'b'], active: 0 }, 'typed', 0)).toEqual({ slots: ['a', 'b'], active: 0, text: 'typed' });
    expect(switchInputTab({ slots: ['a', 'b'], active: 0 }, 'typed', 5)).toEqual({ slots: ['a', 'b'], active: 0, text: 'typed' });
  });

  it(`stops at ${MAX_INPUT_TABS} tabs`, () => {
    // Arrange
    const full = { slots: Array.from({ length: MAX_INPUT_TABS }, (_, i) => `t${i}`), active: 0 };

    // Act
    const next = addInputTab(full, 't0');

    // Assert
    expect(next.slots).toHaveLength(MAX_INPUT_TABS);
    expect(next.active).toBe(0);
    expect(next.text).toBe('t0');
  });

  it('lists the tabs with text, reading the front tab from the editor', () => {
    expect(filledInputTabs({ slots: ['a', '', 'stale'], active: 2 }, ' ')).toEqual([0]);
  });

  it('records every tab with text as one draft, so closing or restarting does not drop the hidden ones', () => {
    expect(inputTabsDraft(initialInputTabs(), '  only one  ')).toBe('  only one  ');
    expect(inputTabsDraft({ slots: ['next task', '', 'old'], active: 2 }, 'answer')).toBe('next task\n\nanswer');
    // Whitespace is only used to decide whether a tab is empty (indentation is not trimmed)
    expect(inputTabsDraft({ slots: ['    indented code', '  '], active: 1 }, '  ')).toBe('    indented code');
    expect(inputTabsDraft({ slots: ['', ''], active: 0 }, '')).toBe('');
  });
});
