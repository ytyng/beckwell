// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { tabDrag } from './tab-drag';

// A bar with 3 tabs of width 100 (x: 0–300, y: 0–32). jsdom does no layout, so the rects are replaced
function rect(left: number, width: number): DOMRect {
  return { left, right: left + width, top: 0, bottom: 32, width, height: 32, x: left, y: 0, toJSON: () => ({}) } as DOMRect;
}

function setup() {
  const bar = document.createElement('div');
  bar.getBoundingClientRect = () => rect(0, 300);
  const captured = new Set<number>();
  bar.setPointerCapture = (id: number) => void captured.add(id);
  bar.releasePointerCapture = (id: number) => void captured.delete(id);
  bar.hasPointerCapture = (id: number) => captured.has(id);
  const items = [1, 2, 3].map((id, index) => {
    const item = document.createElement('div');
    item.dataset.tabId = String(id);
    item.getBoundingClientRect = () => rect(index * 100, 100);
    const close = document.createElement('button');
    close.dataset.tabNoDrag = '';
    item.append(document.createElement('button'), close);
    bar.append(item);
    return item;
  });
  document.body.append(bar);
  const onMove = vi.fn();
  const onStart = vi.fn();
  const onEnd = vi.fn();
  const action = tabDrag(bar, { onMove, onStart, onEnd });
  const pointer = (type: string, target: EventTarget, x: number, buttons = 1) =>
    target.dispatchEvent(new PointerEvent(type, { bubbles: true, button: 0, buttons, isPrimary: true, pointerId: 1, clientX: x, clientY: 10 }));
  return { bar, items, onMove, onStart, onEnd, action, pointer, captured };
}

describe('tabDrag', () => {
  let ctx: ReturnType<typeof setup>;
  beforeEach(() => {
    ctx = setup();
  });
  afterEach(() => {
    ctx.action.destroy?.();
    ctx.bar.remove();
  });

  it('moves the dragged tab after the tab whose right half it is released on', () => {
    // Arrange
    const { items, onMove, onStart, pointer } = ctx;

    // Act
    pointer('pointerdown', items[0].firstChild!, 50);
    pointer('pointermove', window, 200);
    pointer('pointermove', window, 280);
    const marked = items[2].dataset.tabDrop === 'after';
    pointer('pointerup', window, 280, 0);

    // Assert
    expect(onStart).toHaveBeenCalledTimes(1);
    expect(ctx.onEnd).toHaveBeenCalledTimes(1);
    expect(marked).toBe(true);
    expect(onMove).toHaveBeenCalledWith(1, 3, false);
    expect(items.some((item) => 'tabDrop' in item.dataset || 'tabDragging' in item.dataset)).toBe(false);
    expect(ctx.captured.size).toBe(0);
  });

  it('moves before the tab whose left half it is released on', () => {
    // Arrange
    const { items, onMove, pointer } = ctx;

    // Act
    pointer('pointerdown', items[2], 250);
    pointer('pointermove', window, 120);
    pointer('pointerup', window, 120, 0);

    // Assert
    expect(onMove).toHaveBeenCalledWith(3, 2, true);
  });

  it('treats a move under the threshold as a click (no capture, no move)', () => {
    // Arrange
    const { items, onMove, onStart, pointer } = ctx;

    // Act
    pointer('pointerdown', items[0], 50);
    pointer('pointermove', window, 53);
    pointer('pointerup', window, 53, 0);

    // Assert
    expect(onStart).not.toHaveBeenCalled();
    expect(ctx.onEnd).not.toHaveBeenCalled();
    expect(onMove).not.toHaveBeenCalled();
    expect(ctx.captured.size).toBe(0);
  });

  it('does not start from the close button', () => {
    // Arrange
    const { items, onMove, pointer } = ctx;

    // Act
    pointer('pointerdown', items[0].lastChild!, 90);
    pointer('pointermove', window, 250);
    pointer('pointerup', window, 250, 0);

    // Assert
    expect(onMove).not.toHaveBeenCalled();
  });

  it('cancels on Escape, stops every Escape until release from reaching other handlers, and keeps the capture', () => {
    // Arrange
    const { items, onMove, pointer } = ctx;
    const later = vi.fn();
    window.addEventListener('keydown', later);
    pointer('pointerdown', items[0], 50);
    pointer('pointermove', window, 250);

    // Act
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
    const capturedAfterEscape = ctx.captured.size;
    pointer('pointermove', window, 280);
    const markedAfterEscape = items.some((item) => 'tabDrop' in item.dataset);
    pointer('pointerup', window, 280, 0);

    // Assert
    window.removeEventListener('keydown', later);
    expect(later).not.toHaveBeenCalled();
    expect(capturedAfterEscape).toBe(1);
    expect(markedAfterEscape).toBe(false);
    expect(onMove).not.toHaveBeenCalled();
    expect(ctx.onEnd).toHaveBeenCalledTimes(1);
    expect(ctx.captured.size).toBe(0);
  });

  it('lets Escape through again once the button is released', () => {
    // Arrange
    const { items, pointer } = ctx;
    const later = vi.fn();
    pointer('pointerdown', items[0], 50);
    pointer('pointermove', window, 250);
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
    pointer('pointerup', window, 250, 0);
    window.addEventListener('keydown', later);

    // Act
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));

    // Assert
    window.removeEventListener('keydown', later);
    expect(later).toHaveBeenCalledTimes(1);
  });

  it.each([
    ['window blur', (bar: HTMLElement) => window.dispatchEvent(new Event('blur'))],
    ['pointercancel', () => window.dispatchEvent(new PointerEvent('pointercancel', { pointerId: 1 }))],
    ['lost pointer capture', (bar: HTMLElement) => bar.dispatchEvent(new PointerEvent('lostpointercapture', { pointerId: 1 }))],
  ])('ends the drag on %s without moving, clearing the marks and the capture', (_name, end) => {
    // Arrange
    const { bar, items, onMove, onEnd, pointer } = ctx;
    pointer('pointerdown', items[0], 50);
    pointer('pointermove', window, 250);

    // Act
    end(bar);
    pointer('pointerup', window, 250, 0);

    // Assert
    expect(onEnd).toHaveBeenCalledTimes(1);
    expect(onMove).not.toHaveBeenCalled();
    expect(items.some((item) => 'tabDrop' in item.dataset || 'tabDragging' in item.dataset)).toBe(false);
    expect(ctx.captured.size).toBe(0);
  });

  it('decides the target where the button is released, even if tabs changed after the last move', () => {
    // Arrange
    const { bar, items, onMove, pointer } = ctx;
    pointer('pointerdown', items[0], 50);
    pointer('pointermove', window, 280);
    const added = document.createElement('div');
    added.dataset.tabId = '4';
    added.getBoundingClientRect = () => rect(300, 100);
    bar.append(added);
    bar.getBoundingClientRect = () => rect(0, 400);

    // Act
    pointer('pointerup', window, 380, 0);

    // Assert
    expect(onMove).toHaveBeenCalledWith(1, 4, false);
  });

  it('does not move when only the release happens outside the bar', () => {
    // Arrange
    const { items, onMove, pointer } = ctx;
    pointer('pointerdown', items[0], 50);
    pointer('pointermove', window, 250);

    // Act
    pointer('pointerup', window, 450, 0);

    // Assert
    expect(onMove).not.toHaveBeenCalled();
  });

  it('drops after the last remaining tab when the marked tab was closed under the pointer', () => {
    // Arrange
    const { items, onMove, pointer } = ctx;
    pointer('pointerdown', items[0], 50);
    pointer('pointermove', window, 280);

    // Act
    items[2].remove();
    pointer('pointerup', window, 280, 0);

    // Assert
    expect(onMove).toHaveBeenCalledWith(1, 2, false);
  });

  it('does not move when released outside the bar', () => {
    // Arrange
    const { items, onMove, pointer } = ctx;
    pointer('pointerdown', items[0], 50);
    pointer('pointermove', window, 250);

    // Act
    pointer('pointermove', window, 400);
    pointer('pointerup', window, 400, 0);

    // Assert
    expect(onMove).not.toHaveBeenCalled();
  });

  it('marks the tabs that move along, and draws the line and drops where placeFor says', () => {
    // Arrange
    const { items, onMove, action, pointer } = ctx;
    action.update?.({ onMove, movesWith: (id) => [id, 2], placeFor: () => ({ id: 2, before: false }) });

    // Act
    pointer('pointerdown', items[0].firstChild!, 50);
    pointer('pointermove', window, 210);
    const dragged = items.map((item) => 'tabDragging' in item.dataset);
    const marked = items.map((item) => item.dataset.tabDrop);
    pointer('pointerup', window, 210, 0);

    // Assert
    expect(dragged).toEqual([true, true, false]);
    expect(marked).toEqual([undefined, 'after', undefined]);
    expect(onMove).toHaveBeenCalledWith(1, 2, false);
    expect(items.some((item) => 'tabDragging' in item.dataset)).toBe(false);
  });

  it('does not move where placeFor has no place', () => {
    // Arrange
    const { items, onMove, action, pointer } = ctx;
    action.update?.({ onMove, placeFor: () => null });

    // Act
    pointer('pointerdown', items[0].firstChild!, 50);
    pointer('pointermove', window, 280);
    const marked = items.some((item) => 'tabDrop' in item.dataset);
    pointer('pointerup', window, 280, 0);

    // Assert
    expect(marked).toBe(false);
    expect(onMove).not.toHaveBeenCalled();
  });
});

describe('tabDrag with the tab bar on the left', () => {
  it('decides the insertion point by the height, not the width', () => {
    // Arrange: 3 tabs of height 32, 200 wide
    const area = (top: number, height: number) => ({ left: 0, right: 200, top, bottom: top + height, width: 200, height, x: 0, y: top, toJSON: () => ({}) }) as DOMRect;
    const bar = document.createElement('div');
    bar.getBoundingClientRect = () => area(0, 96);
    bar.setPointerCapture = () => {};
    bar.hasPointerCapture = () => false;
    const items = [1, 2, 3].map((id, index) => {
      const item = document.createElement('div');
      item.dataset.tabId = String(id);
      item.getBoundingClientRect = () => area(index * 32, 32);
      bar.append(item);
      return item;
    });
    document.body.append(bar);
    const onMove = vi.fn();
    const action = tabDrag(bar, { onMove, vertical: true });
    const pointer = (type: string, target: EventTarget, y: number, buttons = 1) =>
      target.dispatchEvent(new PointerEvent(type, { bubbles: true, button: 0, buttons, isPrimary: true, pointerId: 1, clientX: 150, clientY: y }));

    // Act: to the upper half of the last tab
    pointer('pointerdown', items[0], 10);
    pointer('pointermove', window, 70);
    pointer('pointerup', window, 70, 0);

    // Assert
    expect(onMove).toHaveBeenCalledWith(1, 3, true);
    action.destroy?.();
    bar.remove();
  });

  it('tells the tabs that share a row apart by the width', () => {
    // Arrange: a main tab (1) with two dots (2, 3) in its row, one dot (4) wrapped to the next row, and another tab (5)
    const area = (left: number, top: number, width: number) => ({ left, right: left + width, top, bottom: top + 32, width, height: 32, x: left, y: top, toJSON: () => ({}) }) as DOMRect;
    const bar = document.createElement('div');
    bar.getBoundingClientRect = () => ({ ...area(0, 0, 200), bottom: 96, height: 96 });
    bar.setPointerCapture = () => {};
    bar.hasPointerCapture = () => false;
    const rects = [area(0, 0, 160), area(160, 0, 20), area(180, 0, 20), area(0, 32, 20), area(0, 64, 200)];
    const items = rects.map((rect, index) => {
      const item = document.createElement('div');
      item.dataset.tabId = String(index + 1);
      if (rect.width === 20) item.dataset.tabInline = '';
      item.getBoundingClientRect = () => rect;
      bar.append(item);
      return item;
    });
    document.body.append(bar);
    const onMove = vi.fn();
    const action = tabDrag(bar, { onMove, vertical: true });
    const pointer = (type: string, target: EventTarget, x: number, y: number, buttons = 1) =>
      target.dispatchEvent(new PointerEvent(type, { bubbles: true, button: 0, buttons, isPrimary: true, pointerId: 1, clientX: x, clientY: y }));
    const dropAt = (x: number, y: number) => {
      pointer('pointerdown', items[4], 100, 80);
      pointer('pointermove', window, x, y);
      pointer('pointerup', window, x, y, 0);
      return onMove.mock.lastCall?.slice(1);
    };

    // Act, Assert
    expect(dropAt(150, 4)).toEqual([1, true]);
    expect(dropAt(150, 28)).toEqual([1, false]);
    expect(dropAt(163, 28)).toEqual([2, true]);
    expect(dropAt(197, 4)).toEqual([3, false]);
    expect(dropAt(3, 60)).toEqual([4, true]);
    // In the empty space after the last dot of a row
    expect(dropAt(120, 36)).toEqual([4, false]);
    action.destroy?.();
    bar.remove();
  });
});
