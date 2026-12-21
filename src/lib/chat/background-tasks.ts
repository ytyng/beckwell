// Display of tasks running in the background (Claude Code's run_in_background Bash commands and subagents)
import type { BackgroundTask } from '$ai-chat/types.ts';

// Claude Code's task_type → kind name (singular, plural). Unknown values become task
const KINDS: Record<string, [string, string]> = {
  local_bash: ['shell', 'shells'],
  local_agent: ['agent', 'agents'],
  remote_agent: ['remote agent', 'remote agents'],
  monitor: ['monitor', 'monitors'],
};
const OTHER: [string, string] = ['task', 'tasks'];

export function taskKind(type: string): string {
  return (KINDS[type] ?? OTHER)[0];
}

function count(n: number, [one, many]: [string, string]): string {
  return `${n} ${n === 1 ? one : many}`;
}

// Example: "3 background tasks"
export function backgroundTasksLabel(tasks: BackgroundTask[]): string {
  return count(tasks.length, ['background task', 'background tasks']);
}

// Count per kind, in order of appearance (example: "2 shells, 1 agent")
export function backgroundTasksBreakdown(tasks: BackgroundTask[]): string {
  const counts = new Map<[string, string], number>();
  for (const task of tasks) {
    const kind = KINDS[task.type] ?? OTHER;
    counts.set(kind, (counts.get(kind) ?? 0) + 1);
  }
  return [...counts].map(([kind, n]) => count(n, kind)).join(', ');
}

// Running time (milliseconds). Examples: "8s", "2m 05s", "1h 03m". Empty if the start time is unknown
export function formatRunningTime(startedAt: number | null, now: number): string {
  if (startedAt === null) return '';
  const seconds = Math.max(0, Math.floor((now - startedAt) / 1000));
  if (seconds < 60) return `${seconds}s`;
  const minutes = Math.floor(seconds / 60);
  if (minutes < 60) return `${minutes}m ${String(seconds % 60).padStart(2, '0')}s`;
  return `${Math.floor(minutes / 60)}h ${String(minutes % 60).padStart(2, '0')}m`;
}
