// @vitest-environment jsdom
import { flushSync, mount, unmount } from 'svelte';
import { afterEach, describe, expect, it, vi } from 'vitest';
import BackgroundTasks from './BackgroundTasks.svelte';
import type { BackgroundTask } from '$ai-chat/types.ts';

function mountTasks(tasks: BackgroundTask[]) {
  const target = document.createElement('div');
  document.body.append(target);
  const component = mount(BackgroundTasks, { target, props: { tasks } });
  flushSync();
  const toggle = () => target.querySelector('button[aria-expanded]') as HTMLButtonElement;
  const rows = () => Array.from(target.querySelectorAll('[role="listitem"]')).map((row) => row.textContent?.replace(/\s+/g, ' ').trim());
  return { target, component, toggle, rows };
}

afterEach(() => {
  vi.useRealTimers();
  document.body.innerHTML = '';
});

describe('BackgroundTasks.svelte', () => {
  it('shows the count and the kinds, with the list closed', () => {
    // Arrange / Act
    const { target, toggle, rows, component } = mountTasks([
      { id: 'b1', type: 'local_bash', description: 'Run the tests', startedAt: 0 },
      { id: 'a1', type: 'local_agent', description: 'Review the diff', startedAt: 0 },
    ]);

    // Assert
    expect(target.textContent).toContain('2 background tasks');
    expect(target.textContent).toContain('1 shell, 1 agent');
    expect(toggle().getAttribute('aria-expanded')).toBe('false');
    expect(rows()).toEqual([]);
    unmount(component);
  });

  it('opens the list with each task and how long it has run, and counts up', () => {
    // Arrange
    vi.useFakeTimers();
    vi.setSystemTime(65_000);
    const { toggle, rows, component } = mountTasks([{ id: 'b1', type: 'local_bash', description: 'Run the tests', startedAt: 0 }]);

    // Act
    toggle().click();
    flushSync();

    // Assert
    expect(rows()).toEqual(['⏺ shell Run the tests 1m 05s']);
    vi.advanceTimersByTime(2000);
    flushSync();
    expect(rows()).toEqual(['⏺ shell Run the tests 1m 07s']);
    unmount(component);
  });

  it('moves the focus to the opened list, where Esc closes it without reaching the chat tab', async () => {
    // Arrange: WebKit does not focus a clicked button, so the list takes the focus itself
    const onClose = vi.fn();
    const target = document.createElement('div');
    document.body.append(target);
    const component = mount(BackgroundTasks, { target, props: { tasks: [{ id: 'b1', type: 'local_bash', description: 'x', startedAt: null }], onClose } });
    flushSync();
    const windowBubble = vi.fn();
    window.addEventListener('keydown', windowBubble);
    (target.querySelector('button[aria-expanded]') as HTMLButtonElement).click();
    await vi.waitFor(() => expect(document.activeElement).toBe(target.querySelector('[role="list"]')));
    const list = target.querySelector('[role="list"]');

    // Act
    list!.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    flushSync();

    // Assert
    expect(target.querySelector('[role="list"]')).toBeNull();
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(windowBubble).not.toHaveBeenCalled();
    window.removeEventListener('keydown', windowBubble);
    unmount(component);
  });

  it('leaves Esc aimed at anything else alone while the list is open (dialogs, find bars, the input)', () => {
    // Arrange
    const { toggle, rows, component } = mountTasks([{ id: 'b1', type: 'local_bash', description: 'x', startedAt: null }]);
    const dialog = document.createElement('input');
    document.body.append(dialog);
    const dialogEsc = vi.fn();
    dialog.addEventListener('keydown', dialogEsc);
    toggle().click();
    flushSync();

    // Act
    dialog.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    flushSync();

    // Assert
    expect(dialogEsc).toHaveBeenCalledTimes(1);
    expect(rows()).toHaveLength(1);
    unmount(component);
  });

  it('does not take Esc while the list is closed', () => {
    // Arrange
    const { toggle, component } = mountTasks([{ id: 'b1', type: 'local_bash', description: 'x', startedAt: null }]);
    const windowBubble = vi.fn();
    window.addEventListener('keydown', windowBubble);

    // Act
    toggle().dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));

    // Assert
    expect(windowBubble).toHaveBeenCalledTimes(1);
    window.removeEventListener('keydown', windowBubble);
    unmount(component);
  });

  async function mountFocused() {
    const onClose = vi.fn();
    const target = document.createElement('div');
    document.body.append(target);
    const component = mount(BackgroundTasks, { target, props: { tasks: [{ id: 'b1', type: 'local_bash', description: 'x', startedAt: null }], onClose } });
    flushSync();
    const toggle = target.querySelector('button[aria-expanded]') as HTMLButtonElement;
    toggle.click();
    await vi.waitFor(() => expect(document.activeElement).toBe(target.querySelector('[role="list"]')));
    return { onClose, component, toggle };
  }

  it('gives the focus back when the list is closed with the button after it had the focus', async () => {
    // Arrange: WebKit moves the focus to the body when the (unfocusable) button is pressed
    const { onClose, component, toggle } = await mountFocused();
    toggle.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }));
    (document.activeElement as HTMLElement).blur();

    // Act
    toggle.click();
    flushSync();

    // Assert
    expect(onClose).toHaveBeenCalledTimes(1);
    unmount(component);
  });

  it('leaves the focus where it is when the list is closed with the button after the focus moved elsewhere', async () => {
    // Arrange: the user moved to the side terminal, then pressed hide
    const { onClose, component, toggle } = await mountFocused();
    const terminal = document.createElement('textarea');
    document.body.append(terminal);
    terminal.focus();
    toggle.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }));

    // Act
    toggle.click();
    flushSync();

    // Assert
    expect(onClose).not.toHaveBeenCalled();
    unmount(component);
  });

  it('forgets a cancelled press, so a later Esc on the button leaves the focus there', async () => {
    // Arrange: press hide with the focus in the list, drag away and release (no click), then tab to the button
    const { onClose, component, toggle } = await mountFocused();
    toggle.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }));
    toggle.focus();

    // Act
    toggle.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    flushSync();

    // Assert
    expect(onClose).not.toHaveBeenCalled();
    unmount(component);
  });

  it('gives the focus back when the last task ends with the focus in the list, and not when it is elsewhere', async () => {
    // Arrange
    const first = await mountFocused();
    // Act
    unmount(first.component);
    // Assert
    expect(first.onClose).toHaveBeenCalledTimes(1);

    const second = await mountFocused();
    const dialog = document.createElement('input');
    document.body.append(dialog);
    dialog.focus();
    unmount(second.component);
    expect(second.onClose).not.toHaveBeenCalled();
  });

  it('stops the clock when the list closes and when it goes away', () => {
    // Arrange
    vi.useFakeTimers();
    const tasks = [{ id: 'b1', type: 'local_bash', description: 'x', startedAt: 0 }];
    const { toggle, component } = mountTasks(tasks);
    toggle().click();
    flushSync();
    expect(vi.getTimerCount()).toBe(1);

    // Act / Assert
    toggle().click();
    flushSync();
    expect(vi.getTimerCount()).toBe(0);
    toggle().click();
    flushSync();
    unmount(component);
    expect(vi.getTimerCount()).toBe(0);
  });
});
