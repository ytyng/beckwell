import { describe, expect, it } from 'vitest';
import { ARROW_INSET, EDGE_MARGIN, placeTooltip } from './tab-tooltip-position';

describe('placeTooltip', () => {
  it('centers the bubble under the tab', () => {
    // Arrange / Act
    const placement = placeTooltip(200, 100, 160, 1000);

    // Assert
    expect(placement).toEqual({ left: 170, arrowX: 80 });
  });

  it('keeps the bubble inside the left edge and moves the arrow to the tab', () => {
    // Arrange / Act
    const placement = placeTooltip(0, 60, 200, 1000);

    // Assert
    expect(placement.left).toBe(EDGE_MARGIN);
    expect(placement.arrowX).toBe(30 - EDGE_MARGIN);
  });

  it('keeps the bubble inside the right edge', () => {
    // Arrange / Act
    const placement = placeTooltip(950, 50, 200, 1000);

    // Assert
    expect(placement.left).toBe(1000 - EDGE_MARGIN - 200);
    // The center of the tab (975) is 183 from the tooltip's left edge (792)
    expect(placement.arrowX).toBe(183);
  });

  it('keeps the arrow off the rounded corner', () => {
    // Arrange / Act
    const placement = placeTooltip(0, 4, 200, 1000);

    // Assert
    expect(placement.arrowX).toBe(ARROW_INSET);
  });

  it('sticks a bubble wider than the window to the left margin', () => {
    // Arrange / Act
    const placement = placeTooltip(10, 40, 500, 300);

    // Assert
    expect(placement.left).toBe(EDGE_MARGIN);
    expect(placement.arrowX).toBe(30 - EDGE_MARGIN);
  });
});
