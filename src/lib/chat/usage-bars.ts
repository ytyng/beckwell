import type { ContextUsage, RateLimitWindow } from '$ai-chat/types.ts';

// The colors and thresholds are those of the author's Claude Code status line (claude-code-statusline), so that the same usage looks the same in both

export type UsageLevel = 'green' | 'yellow' | 'red' | 'purple';

const BRIGHTNESS = 0.75;
const RGB: Record<UsageLevel, [number, number, number]> = {
  green: [100, 220, 100],
  yellow: [255, 210, 50],
  red: [255, 90, 90],
  purple: [200, 110, 255],
};

export function levelColor(level: UsageLevel): string {
  return `rgb(${RGB[level].map((value) => Math.trunc(value * BRIGHTNESS)).join(', ')})`;
}

export function limitLevel(percent: number): UsageLevel {
  return percent >= 80 ? 'red' : percent >= 50 ? 'yellow' : 'green';
}

export function contextLevel(percent: number): UsageLevel {
  return percent > 70 ? 'purple' : percent > 50 ? 'red' : percent > 30 ? 'yellow' : 'green';
}

const WEEK_MINUTES = 7 * 24 * 60;
const WEEK_MS = WEEK_MINUTES * 60_000;

// Usage at the end of the week at the pace so far. null when it cannot be told: no reset time, or too early in the week, when it swings widely
export function projectedWeek(percent: number, resetsAt: number | null, now: number): number | null {
  if (resetsAt === null || resetsAt <= 0) return null;
  const elapsed = (now - (resetsAt * 1000 - WEEK_MS)) / WEEK_MS;
  return elapsed < 0.05 ? null : percent / elapsed;
}

export function weekLevel(percent: number, resetsAt: number | null, now: number): UsageLevel {
  const base = limitLevel(percent);
  const projected = projectedWeek(percent, resetsAt, now);
  if (projected === null) return base;
  if (projected >= 140) return 'purple';
  if (projected >= 120) return 'red';
  return projected >= 100 && base !== 'red' ? 'yellow' : base;
}

export type UsageBar = { label: string; name: string; percent: number; level: UsageLevel; title: string };

function timeUntil(ms: number): string {
  const minutes = Math.max(0, Math.floor(ms / 60_000));
  const [days, hours, rest] = [Math.floor(minutes / 1440), Math.floor((minutes % 1440) / 60), minutes % 60];
  return days > 0 ? `${days}d ${hours}h` : hours > 0 ? `${hours}h ${rest}m` : `${rest}m`;
}

const exact = (percent: number) => `${Number(percent.toFixed(1))}%`;

export function usageBars(rateLimits: RateLimitWindow[], context: ContextUsage | null, now: number): UsageBar[] {
  const bars = rateLimits
    // After the reset, the value is that of the window before
    .filter(({ resetsAt }) => resetsAt === null || resetsAt * 1000 > now)
    .map(({ label, usedPercent, resetsAt, durationMinutes }): UsageBar => {
      const week = durationMinutes === WEEK_MINUTES;
      const projected = week ? projectedWeek(usedPercent, resetsAt, now) : null;
      const title = [
        `${label} usage limit: ${exact(usedPercent)} used`,
        ...(resetsAt === null ? [] : [`Resets ${new Date(resetsAt * 1000).toLocaleString()} (in ${timeUntil(resetsAt * 1000 - now)})`]),
        ...(projected === null ? [] : [`At this pace: ${Math.round(projected)}% by the reset`]),
      ].join('\n');
      return { label, name: `${label} usage limit`, percent: usedPercent, level: week ? weekLevel(usedPercent, resetsAt, now) : limitLevel(usedPercent), title };
    });
  if (!context) return bars;
  const percent = (context.usedTokens / context.windowTokens) * 100;
  const title = `Context: ${exact(percent)} used\n${context.usedTokens.toLocaleString()} of ${context.windowTokens.toLocaleString()} tokens`;
  return [...bars, { label: 'Ctx', name: 'Context', percent, level: contextLevel(percent), title }];
}
