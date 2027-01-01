import { describe, expect, it } from 'vitest';
import { contextLevel, levelColor, limitLevel, usageBars, weekLevel } from './usage-bars';

const DAY = 86_400_000;
const NOW = Date.UTC(2027, 0, 4);
// The reset time (seconds) when this many days of the week have passed
const resetAfter = (days: number) => (NOW + (7 - days) * DAY) / 1000;

it.each([[0, 'green'], [49.9, 'green'], [50, 'yellow'], [79.9, 'yellow'], [80, 'red'], [100, 'red']])('limit %d%% is %s', (percent, level) => {
  expect(limitLevel(percent)).toBe(level);
});

it.each([[30, 'green'], [30.1, 'yellow'], [50, 'yellow'], [50.1, 'red'], [70, 'red'], [70.1, 'purple']])('context %d%% is %s', (percent, level) => {
  expect(contextLevel(percent)).toBe(level);
});

describe('the week', () => {
  // Half of the week has passed, so the projection is twice the usage
  it.each([[49, 'green'], [50, 'yellow'], [59, 'yellow'], [60, 'red'], [69, 'red'], [70, 'purple'], [90, 'purple']])('%d%% at half of it is %s', (percent, level) => {
    expect(weekLevel(percent, resetAfter(3.5), NOW)).toBe(level);
  });

  it.each([[25, 1.75, 'yellow'], [30, 1.75, 'red'], [35, 1.75, 'purple'], [24, 1.75, 'green'], [85, 6, 'red'], [85, 5.95, 'red'], [75, 6.9, 'yellow']])('%d%% after %d days is %s', (percent, days, level) => {
    expect(weekLevel(percent, resetAfter(days), NOW)).toBe(level);
  });

  it('does not project in the first 5% of it, nor without a reset time', () => {
    expect(weekLevel(20, resetAfter(7 * 0.049), NOW)).toBe('green');
    expect(weekLevel(20, resetAfter(7 * 0.051), NOW)).toBe('purple');
    expect(weekLevel(49, null, NOW)).toBe('green');
    expect(weekLevel(80, null, NOW)).toBe('red');
  });
});

it('has the colors of the status line', () => {
  expect((['green', 'yellow', 'red', 'purple'] as const).map(levelColor)).toEqual(['rgb(75, 165, 75)', 'rgb(191, 157, 37)', 'rgb(191, 67, 67)', 'rgb(150, 82, 191)']);
});

describe('usageBars', () => {
  it('has a bar for each window and the context, and projects only the week', () => {
    const bars = usageBars(
      [
        { label: '5h', usedPercent: 25.4, resetsAt: NOW / 1000 + 5400, durationMinutes: 300 },
        { label: '7d', usedPercent: 35, resetsAt: resetAfter(1.75), durationMinutes: 10080 },
      ],
      { usedTokens: 62_000, windowTokens: 200_000 },
      NOW,
    );
    expect(bars.map(({ label, level }) => [label, level])).toEqual([['5h', 'green'], ['7d', 'purple'], ['Ctx', 'yellow']]);
    expect(bars[0].title).toContain('25.4% used');
    expect(bars[0].title).toContain('(in 1h 30m)');
    expect(bars[1].title).toContain('At this pace: 140%');
    expect(bars[2].percent).toBe(31);
  });

  it('leaves out what is not known, and a window that has been reset since', () => {
    expect(usageBars([], null, NOW)).toEqual([]);
    expect(usageBars([{ label: '5h', usedPercent: 90, resetsAt: NOW / 1000, durationMinutes: 300 }], null, NOW)).toEqual([]);
  });
});
