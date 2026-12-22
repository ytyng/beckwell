import { describe, expect, it } from 'vitest';
import { clampPaneWidth, planSidePane, restoredWindow } from './side-terminal';

const workArea = { x: 0, y: 25, width: 3000, height: 1800 };

describe('planSidePane', () => {
  it('widens the window to the right by half of its content when there is room', () => {
    // Arrange
    const window = { x: 0, y: 50, width: 2000, height: 1000 };

    // Act
    const plan = planSidePane(window, workArea, 1000, 2);

    // Assert
    expect(plan).toEqual({ kind: 'widen', window: { x: 0, y: 50, width: 3000, height: 1000 }, paneWidth: 500 });
  });

  it('widens by at least the minimum pane width', () => {
    // Arrange: half (350) is narrower than the minimum (400)
    const window = { x: 100, y: 50, width: 1400, height: 1000 };

    // Act
    const plan = planSidePane(window, workArea, 700, 2);

    // Assert
    expect(plan).toEqual({ kind: 'widen', window: { x: 100, y: 50, width: 2200, height: 1000 }, paneWidth: 400 });
  });

  it('moves the window to the left when the room on the right is not enough', () => {
    // Arrange: the space on the right is 400 and on the left 1000 (even combined, not enough for half, 1600)
    const window = { x: 1000, y: 50, width: 1600, height: 1000 };

    // Act
    const plan = planSidePane(window, workArea, 1600, 2);

    // Assert
    expect(plan).toEqual({ kind: 'widen', window: { x: 0, y: 50, width: 3000, height: 1000 }, paneWidth: 700 });
  });

  it('splits the window when the room is narrower than the minimum pane', () => {
    // Arrange: the space is 600 combined (300 logical)
    const window = { x: 200, y: 50, width: 2400, height: 1000 };

    // Act
    const plan = planSidePane(window, workArea, 1201, 2);

    // Assert: the content and sub-terminal are split 2:1
    expect(plan).toEqual({ kind: 'split', paneWidth: 400 });
  });

  it('does not count the part of the window outside the work area as room', () => {
    // Arrange: the window sticks out past the right of the screen
    const window = { x: 2500, y: 50, width: 1000, height: 1000 };

    // Act
    const plan = planSidePane(window, workArea, 1000, 2);

    // Assert: only the space on the left (2500) is used
    expect(plan).toEqual({ kind: 'widen', window: { x: 1500, y: 50, width: 2000, height: 1000 }, paneWidth: 500 });
  });
});

describe('restoredWindow', () => {
  const original = { x: 1000, y: 50, width: 1600, height: 1000 };
  const applied = { x: 0, y: 50, width: 2800, height: 1000 };

  it('returns the original size and position when the window was not changed', () => {
    // Arrange / Act / Assert
    expect(restoredWindow(original, applied, applied)).toEqual(original);
  });

  it('keeps how far the user moved the window', () => {
    // Arrange / Act / Assert
    expect(restoredWindow(original, applied, { ...applied, x: 100, y: 80 })).toEqual({ x: 1100, y: 80, width: 1600, height: 1000 });
  });

  it('does not restore a window the user resized', () => {
    // Arrange / Act / Assert
    expect(restoredWindow(original, applied, { ...applied, width: 2000 })).toBeNull();
  });
});

describe('clampPaneWidth', () => {
  it('leaves room for the chat and the pane', () => {
    // Arrange / Act / Assert
    expect(clampPaneWidth(100, 1200)).toBe(200);
    expect(clampPaneWidth(1100, 1200)).toBe(880);
    expect(clampPaneWidth(500.4, 1200)).toBe(500);
  });
});
