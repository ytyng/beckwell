import { describe, expect, it } from 'vitest';
import { tabSideFor, type TabSide } from './tab-position';

describe('tabSideFor', () => {
  it('stays on the chosen side whatever the size', () => {
    expect(tabSideFor('top', 'left', 100, 300)).toBe('top');
    expect(tabSideFor('left', 'top', 0, 3000)).toBe('left');
  });

  it('moves to the left when the tabs no longer fit on the top (9 tabs in 1000px)', () => {
    expect(tabSideFor('responsive', 'top', 9, 1000)).toBe('top');
    expect(tabSideFor('responsive', 'top', 10, 1000)).toBe('left');
  });

  it('returns to the top only with room for one more tab', () => {
    expect(tabSideFor('responsive', 'left', 9, 1000)).toBe('left');
    expect(tabSideFor('responsive', 'left', 8, 1000)).toBe('top');
  });

  it('settles at every count and width: asking again never changes the answer', () => {
    for (let width = 100; width <= 2000; width += 10) {
      for (let count = 0; count <= 25; count++) {
        for (const start of ['top', 'left'] as TabSide[]) {
          const side = tabSideFor('responsive', start, count, width);
          expect(tabSideFor('responsive', side, count, width)).toBe(side);
        }
      }
    }
  });
});
