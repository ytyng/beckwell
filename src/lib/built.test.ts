// builtLine (built.ts): the second line of the About screen. The date and time are built from local values (`new Date(2026, 11, 3, 10, 20)`).
// CI runs in UTC, so building from Unix seconds would make the expected value depend on the machine's time zone
import { describe, expect, it } from 'vitest';
import { builtLine, zoneName } from './built';

describe('builtLine', () => {
  it('formats the local date and time to the minute with the zone in parentheses', () => {
    expect(builtLine(new Date(2026, 11, 3, 10, 20, 59), 'JST')).toBe('(2026-12-03 10:20 JST)');
  });

  it('pads single-digit months, days, hours and minutes', () => {
    expect(builtLine(new Date(2026, 0, 5, 7, 3), 'PDT')).toBe('(2026-01-05 07:03 PDT)');
  });

  it('keeps a numeric abbreviation as the OS gives it', () => {
    expect(builtLine(new Date(2026, 11, 3, 0, 0), '+04')).toBe('(2026-12-03 00:00 +04)');
  });

  it("falls back to the WebView's name when the OS has none", () => {
    expect(builtLine(new Date(2026, 11, 3, 23, 59), null, () => 'GMT+9')).toBe('(2026-12-03 23:59 GMT+9)');
    expect(builtLine(new Date(2026, 11, 3, 23, 59), '', () => 'GMT+9')).toBe('(2026-12-03 23:59 GMT+9)');
  });

  it('leaves the zone out rather than a trailing space when nothing names it', () => {
    expect(builtLine(new Date(2026, 11, 3, 10, 20), null, () => '')).toBe('(2026-12-03 10:20)');
  });
});

describe('zoneName', () => {
  it('names the zone', () => {
    // Which name it is depends on the machine and the display language
    expect(zoneName(new Date(2026, 11, 3, 10, 20))).not.toBe('');
  });
});
