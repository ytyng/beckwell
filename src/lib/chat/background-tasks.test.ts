import { describe, expect, it } from 'vitest';
import { backgroundTasksBreakdown, backgroundTasksLabel, formatRunningTime, taskKind } from './background-tasks';
import type { BackgroundTask } from '$ai-chat/types.ts';

const task = (id: string, type: string): BackgroundTask => ({ id, type, description: id, startedAt: 0 });

describe('background tasks', () => {
  it('names the kinds Claude Code reports and falls back to task', () => {
    expect([taskKind('local_bash'), taskKind('local_agent'), taskKind('something_new')]).toEqual(['shell', 'agent', 'task']);
  });

  it('counts the tasks with the right plural', () => {
    expect(backgroundTasksLabel([task('a', 'local_bash')])).toBe('1 background task');
    expect(backgroundTasksLabel([task('a', 'local_bash'), task('b', 'local_agent')])).toBe('2 background tasks');
  });

  it('breaks the count down by kind in the order they appear', () => {
    // Arrange
    const tasks = [task('a', 'local_bash'), task('b', 'local_agent'), task('c', 'local_bash'), task('d', 'x'), task('e', 'y')];

    // Act
    const breakdown = backgroundTasksBreakdown(tasks);

    // Assert
    expect(breakdown).toBe('2 shells, 1 agent, 2 tasks');
  });

  it('formats the running time', () => {
    expect(formatRunningTime(0, 8_900)).toBe('8s');
    expect(formatRunningTime(0, 125_000)).toBe('2m 05s');
    expect(formatRunningTime(0, 3_780_000)).toBe('1h 03m');
    expect(formatRunningTime(10_000, 0)).toBe('0s');
    expect(formatRunningTime(null, 1000)).toBe('');
  });
});
