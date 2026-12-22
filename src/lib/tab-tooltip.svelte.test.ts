// @vitest-environment jsdom
import { flushSync, mount, unmount } from 'svelte';
import { describe, expect, it } from 'vitest';
import TabTooltip from './TabTooltip.svelte';

function box(left: number, width: number): DOMRect {
  return { left, right: left + width, top: 0, bottom: 32, width, height: 32, x: left, y: 0, toJSON: () => ({}) } as DOMRect;
}

describe('TabTooltip.svelte', () => {
  it('measures the visible range on the tab bar even when the tab sits in a wrapper without a box (display: contents)', () => {
    // Arrange: at the left end of the tab bar, the left half of the tab (0 to 200) is scrolled out of view
    const bar = document.createElement('div');
    bar.dataset.annotate = 'tab-bar';
    bar.getBoundingClientRect = () => box(100, 600);
    const wrapper = document.createElement('div');
    wrapper.style.display = 'contents';
    wrapper.getBoundingClientRect = () => box(0, 0);
    const anchor = document.createElement('div');
    anchor.getBoundingClientRect = () => box(0, 200);
    wrapper.append(anchor);
    bar.append(wrapper);
    document.body.append(bar);
    const target = document.createElement('div');
    document.body.append(target);
    Object.defineProperty(document.documentElement, 'clientWidth', { configurable: true, value: 1000 });

    // Act
    const component = mount(TabTooltip, { target, props: { anchor, title: 'Tab' } });
    flushSync();
    const tooltip = target.querySelector<HTMLElement>('[role="tooltip"]')!;
    const left = parseFloat(tooltip.style.left);

    // Assert (placed at the middle of the visible 100 to 200 = 150; jsdom gives the bubble a width of 0, so its left edge is that middle)
    expect(left).toBe(150);
    unmount(component);
    bar.remove();
    target.remove();
  });
});
