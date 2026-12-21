import { describe, expect, it } from 'vitest';
import { moveTab } from './tab-order';

const tabs = [{ id: 1 }, { id: 2 }, { id: 3 }, { id: 4 }];
const ids = (list: { id: number }[] | null) => list?.map((tab) => tab.id) ?? null;

describe('moveTab', () => {
  it('moves a tab before or after the target, both forward and backward', () => {
    // Act / Assert
    expect(ids(moveTab(tabs, 1, 3, false))).toEqual([2, 3, 1, 4]);
    expect(ids(moveTab(tabs, 1, 4, false))).toEqual([2, 3, 4, 1]);
    expect(ids(moveTab(tabs, 4, 1, true))).toEqual([4, 1, 2, 3]);
    expect(ids(moveTab(tabs, 4, 2, false))).toEqual([1, 2, 4, 3]);
  });

  it('keeps the same objects and leaves the input untouched', () => {
    // Act
    const moved = moveTab(tabs, 2, 4, true)!;

    // Assert
    expect(moved[1]).toBe(tabs[2]);
    expect(ids(tabs)).toEqual([1, 2, 3, 4]);
  });

  it('returns null when nothing would change', () => {
    // Act / Assert
    expect(moveTab(tabs, 2, 2, true)).toBeNull();
    expect(moveTab(tabs, 2, 3, true)).toBeNull();
    expect(moveTab(tabs, 2, 1, false)).toBeNull();
    expect(moveTab(tabs, 9, 1, true)).toBeNull();
    expect(moveTab(tabs, 1, 9, true)).toBeNull();
  });
});
