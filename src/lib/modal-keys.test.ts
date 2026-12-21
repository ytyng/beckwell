// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from 'vitest';
import { rememberFocus, swallowEscapeRepeat, trapTab } from './modal-keys';

function key(type: 'keydown' | 'keyup', key: string, init: KeyboardEventInit = {}) {
  const event = new KeyboardEvent(type, { key, bubbles: true, cancelable: true, ...init });
  document.body.dispatchEvent(event);
  return event;
}

afterEach(() => {
  document.body.innerHTML = '';
});

describe('swallowEscapeRepeat', () => {
  it('stops repeated Esc keydowns until the key is released', () => {
    // Arrange
    const chatEsc = vi.fn();
    window.addEventListener('keydown', chatEsc);
    swallowEscapeRepeat();

    // Act
    const repeated = key('keydown', 'Escape', { repeat: true });
    key('keyup', 'Escape');
    const fresh = key('keydown', 'Escape');

    // Assert
    expect(repeated.defaultPrevented).toBe(true);
    expect(fresh.defaultPrevented).toBe(false);
    expect(chatEsc).toHaveBeenCalledTimes(1);
    window.removeEventListener('keydown', chatEsc);
  });

  it('lets other keys and a fresh press through', () => {
    // Arrange
    const stop = swallowEscapeRepeat();

    // Act
    const other = key('keydown', 'a', { repeat: true });
    const fresh = key('keydown', 'Escape');
    const repeatedAfterFresh = key('keydown', 'Escape', { repeat: true });

    // Assert: a fresh press means the held key was released, so the guard is gone
    expect(other.defaultPrevented).toBe(false);
    expect(fresh.defaultPrevented).toBe(false);
    expect(repeatedAfterFresh.defaultPrevented).toBe(false);
    stop();
  });
});

describe('trapTab', () => {
  function dialogWith(...labels: string[]) {
    const dialog = document.createElement('div');
    for (const label of labels) {
      const button = document.createElement('button');
      button.textContent = label;
      dialog.appendChild(button);
    }
    document.body.appendChild(dialog);
    return { dialog, buttons: Array.from(dialog.querySelectorAll('button')) };
  }

  it('wraps Tab from the last element and Shift+Tab from the first', () => {
    // Arrange
    const { dialog, buttons } = dialogWith('one', 'two');
    buttons[1].focus();

    // Act / Assert
    const tab = new KeyboardEvent('keydown', { key: 'Tab', cancelable: true });
    trapTab(tab, dialog);
    expect(tab.defaultPrevented).toBe(true);
    expect(document.activeElement).toBe(buttons[0]);

    const shiftTab = new KeyboardEvent('keydown', { key: 'Tab', shiftKey: true, cancelable: true });
    trapTab(shiftTab, dialog);
    expect(document.activeElement).toBe(buttons[1]);
  });

  it('brings a focus outside the dialog back in', () => {
    // Arrange
    const outside = document.createElement('input');
    document.body.appendChild(outside);
    const { dialog, buttons } = dialogWith('only');
    outside.focus();

    // Act
    trapTab(new KeyboardEvent('keydown', { key: 'Tab', cancelable: true }), dialog);

    // Assert
    expect(document.activeElement).toBe(buttons[0]);
  });
});

describe('rememberFocus', () => {
  it('gives the focus back to the element outside the modals, also after one modal replaced another', () => {
    // Arrange
    const input = document.createElement('input');
    const modal = document.createElement('div');
    modal.setAttribute('data-modal', '');
    const close = document.createElement('button');
    modal.appendChild(close);
    document.body.append(input, modal);
    input.focus();
    rememberFocus(); // the first modal opens from the input
    close.focus();

    // Act: the second modal opens while the focus is in the first one
    const restore = rememberFocus();
    modal.remove();
    restore();

    // Assert
    expect(document.activeElement).toBe(input);
  });
});
