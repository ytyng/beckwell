// @vitest-environment jsdom
import { flushSync, mount, unmount } from 'svelte';
import { describe, expect, it, vi } from 'vitest';
import CloseTabConfirm from './CloseTabConfirm.svelte';

function mountConfirm(unsaved = false) {
  const target = document.createElement('div');
  document.body.appendChild(target);
  const handlers = { onConfirm: vi.fn(), onCancel: vi.fn() };
  const component = mount(CloseTabConfirm, { target, props: { title: 'Chat 3', target: 'amedeo', unsaved, ...handlers } });
  flushSync();
  const button = (label: string) => Array.from(target.querySelectorAll('button')).find((b) => b.textContent?.trim() === label) as HTMLButtonElement;
  const cleanup = () => {
    unmount(component);
    target.remove();
  };
  return { target, handlers, button, cleanup };
}

function press(key: string, init: KeyboardEventInit = {}) {
  const event = new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true, ...init });
  (document.activeElement ?? document.body).dispatchEvent(event);
  flushSync();
  return event;
}

describe('CloseTabConfirm.svelte', () => {
  it('names the tab and the target the draft is kept for', () => {
    // Arrange / Act
    const { target, cleanup } = mountConfirm();

    // Assert
    expect(target.querySelector('[role="alertdialog"]')?.textContent).toContain('Close “Chat 3”?');
    expect(target.textContent).toContain('amedeo');
    cleanup();
  });

  it('focuses Cancel first, so that a stray Enter does not close the tab', () => {
    // Arrange / Act
    const { button, handlers, cleanup } = mountConfirm();

    // Assert
    expect(document.activeElement).toBe(button('Cancel'));
    button('Cancel').click();
    expect(handlers.onCancel).toHaveBeenCalledTimes(1);
    expect(handlers.onConfirm).not.toHaveBeenCalled();
    cleanup();
  });

  it('closes the tab only from the Close Tab button', () => {
    // Arrange
    const { button, handlers, cleanup } = mountConfirm();

    // Act
    button('Close Tab').click();

    // Assert
    expect(handlers.onConfirm).toHaveBeenCalledTimes(1);
    expect(handlers.onCancel).not.toHaveBeenCalled();
    cleanup();
  });

  it('cancels on Escape and keeps the key from reaching the handlers behind it', () => {
    // Arrange
    const { handlers, cleanup } = mountConfirm();
    const behind = vi.fn();
    window.addEventListener('keydown', behind);

    // Act
    const event = press('Escape');

    // Assert
    expect(handlers.onCancel).toHaveBeenCalledTimes(1);
    expect(handlers.onConfirm).not.toHaveBeenCalled();
    expect(event.defaultPrevented).toBe(true);
    expect(behind).not.toHaveBeenCalled();
    window.removeEventListener('keydown', behind);
    cleanup();
  });

  it('cancels when the backdrop is clicked, but not when the dialog itself is', () => {
    // Arrange
    const { target, handlers, cleanup } = mountConfirm();

    // Act
    (target.querySelector('[role="alertdialog"]') as HTMLElement).click();
    const afterDialog = handlers.onCancel.mock.calls.length;
    (target.querySelector('[data-annotate="backdrop-close-tab"]') as HTMLElement).click();

    // Assert
    expect(afterDialog).toBe(0);
    expect(handlers.onCancel).toHaveBeenCalledTimes(1);
    cleanup();
  });

  it('keeps Tab moving between the two buttons', () => {
    // Arrange
    const { button, cleanup } = mountConfirm();

    // Act / Assert
    press('Tab');
    expect(document.activeElement).toBe(button('Close Tab'));
    press('Tab', { shiftKey: true });
    expect(document.activeElement).toBe(button('Cancel'));
    cleanup();
  });

  it('takes the focus back when something behind the dialog grabs it', () => {
    // Arrange
    const { button, cleanup } = mountConfirm();
    const behind = document.createElement('textarea');
    document.body.appendChild(behind);

    // Act
    behind.focus();
    flushSync();

    // Assert
    expect(document.activeElement).toBe(button('Cancel'));
    behind.remove();
    cleanup();
  });

  it('says that the draft could not be saved, and asks again, when told so', () => {
    // Arrange / Act
    const { target, button, handlers, cleanup } = mountConfirm(true);

    // Assert
    expect(target.querySelector('[data-annotate="text-close-tab-unsaved"]')?.textContent).toContain('could not be saved');
    expect(button('Close Tab')).toBeUndefined();
    button('Close Anyway').click();
    expect(handlers.onConfirm).toHaveBeenCalledTimes(1);
    cleanup();
  });

  it('ignores other keys', () => {
    // Arrange
    const { handlers, cleanup } = mountConfirm();

    // Act
    press('a');
    press('w', { metaKey: true });

    // Assert
    expect(handlers.onCancel).not.toHaveBeenCalled();
    expect(handlers.onConfirm).not.toHaveBeenCalled();
    cleanup();
  });
});
