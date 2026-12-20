// バックグラウンドで動いているタスク (Claude Code の run_in_background の Bash やサブエージェント) の表示
import type { BackgroundTask } from '$ai-chat/types.ts';

// Claude Code の task_type → 種類の名前 (単数, 複数)。知らない値は task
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

// 例: "3 background tasks"
export function backgroundTasksLabel(tasks: BackgroundTask[]): string {
  return count(tasks.length, ['background task', 'background tasks']);
}

// 種類ごとの数。現れた順に並べる (例: "2 shells, 1 agent")
export function backgroundTasksBreakdown(tasks: BackgroundTask[]): string {
  const counts = new Map<[string, string], number>();
  for (const task of tasks) {
    const kind = KINDS[task.type] ?? OTHER;
    counts.set(kind, (counts.get(kind) ?? 0) + 1);
  }
  return [...counts].map(([kind, n]) => count(n, kind)).join(', ');
}

// 動いている時間 (ミリ秒)。例: "8s"、"2m 05s"、"1h 03m"。開始時刻が分からなければ空
export function formatRunningTime(startedAt: number | null, now: number): string {
  if (startedAt === null) return '';
  const seconds = Math.max(0, Math.floor((now - startedAt) / 1000));
  if (seconds < 60) return `${seconds}s`;
  const minutes = Math.floor(seconds / 60);
  if (minutes < 60) return `${minutes}m ${String(seconds % 60).padStart(2, '0')}s`;
  return `${Math.floor(minutes / 60)}h ${String(minutes % 60).padStart(2, '0')}m`;
}
