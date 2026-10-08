// @vitest-environment jsdom
import { flushSync, mount, unmount } from 'svelte';
import { describe, expect, it, vi } from 'vitest';
import MessageQueue from './MessageQueue.svelte';
import { createQueued, type QueuedMessage } from './queue';

function mountQueue(texts: string[], held = false) {
  const target = document.createElement('div');
  const handlers = { onEdit: vi.fn(), onMerge: vi.fn(), onRemove: vi.fn(), onResume: vi.fn() };
  const queue = $state<QueuedMessage[]>(texts.map(createQueued));
  const component = mount(MessageQueue, { target, props: { queue, held, ...handlers } });
  flushSync();
  const buttons = () => Array.from(target.querySelectorAll('button'));
  const button = (label: string) => buttons().find((b) => b.getAttribute('aria-label') === label || b.textContent?.trim() === label) as HTMLButtonElement;
  const textareas = () => Array.from(target.querySelectorAll('textarea'));
  return { target, queue, component, handlers, button, textareas };
}

describe('MessageQueue.svelte', () => {
  it('lists the messages in order as editable textareas with the count in the header', () => {
    // Arrange / Act
    const { target, textareas, component } = mountQueue(['first', 'second\nline']);

    // Assert
    expect(target.textContent).toContain('Queued (2)');
    expect(target.textContent).toContain('sent in order when the agent is idle');
    expect(textareas().map((t) => t.value)).toEqual(['first', 'second\nline']);
    expect(textareas()[1].rows).toBe(2);
    unmount(component);
  });

  it('reports edits with the index without touching the queue itself', () => {
    // Arrange
    const { queue, textareas, handlers, component } = mountQueue(['first', 'second']);

    // Act
    textareas()[1].value = 'changed';
    textareas()[1].dispatchEvent(new Event('input', { bubbles: true }));

    // Assert
    expect(handlers.onEdit).toHaveBeenCalledWith(1, 'changed');
    expect(queue[1].text).toBe('second');
    unmount(component);
  });

  it('offers ↑+ for every message but the first, and asks to merge that index', () => {
    // Arrange
    const { button, handlers, component } = mountQueue(['first', 'second', 'third']);

    // Act
    button('Append queued message 3 to the one above').click();

    // Assert
    expect(button('Append queued message 1 to the one above').disabled).toBe(true);
    expect(button('Append queued message 2 to the one above').disabled).toBe(false);
    expect(handlers.onMerge).toHaveBeenCalledWith(2);
    expect(handlers.onMerge).toHaveBeenCalledTimes(1);
    unmount(component);
  });

  it('asks to remove the message by index', () => {
    // Arrange
    const { button, handlers, component } = mountQueue(['first', 'second']);

    // Act
    button('Remove queued message 1').click();

    // Assert
    expect(handlers.onRemove).toHaveBeenCalledWith(0);
    unmount(component);
  });

  it('shows the held state with a Resume button after Stop or Restart', () => {
    // Arrange
    const { target, button, handlers, component } = mountQueue(['first'], true);

    // Act
    button('Resume').click();

    // Assert
    expect(target.textContent).toContain('held');
    expect(handlers.onResume).toHaveBeenCalledTimes(1);
    unmount(component);
  });

  it('re-renders the textareas when the queue changes', () => {
    // Arrange
    const { queue, textareas, component } = mountQueue(['first', 'second']);

    // Act
    queue[0].text = 'first\n\nsecond';
    queue.splice(1, 1);
    flushSync();

    // Assert
    expect(textareas().map((t) => t.value)).toEqual(['first\n\nsecond']);
    expect(textareas()[0].rows).toBe(3);
    unmount(component);
  });
});
