// Keyboard and focus handling shared by the read-only modals (AboutModal, LicensesModal).

const FOCUSABLE =
  'a[href], button:not(:disabled), input:not(:disabled), select:not(:disabled), textarea:not(:disabled), [tabindex]:not([tabindex="-1"])';

/**
 * Keeps Tab / Shift+Tab inside `container` (the same rule as SettingsModal's trapTab): from the last
 * focusable element Tab goes to the first, from the first Shift+Tab goes to the last, and a focus
 * outside the container is brought in.
 */
export function trapTab(event: KeyboardEvent, container: HTMLElement | null) {
  if (event.key !== 'Tab' || !container) return;
  const focusable = Array.from(container.querySelectorAll<HTMLElement>(FOCUSABLE));
  if (focusable.length === 0) {
    event.preventDefault();
    return;
  }
  const first = focusable[0];
  const last = focusable[focusable.length - 1];
  const active = document.activeElement;
  if (event.shiftKey && (active === first || !container.contains(active))) {
    event.preventDefault();
    last.focus();
  } else if (!event.shiftKey && (active === last || !container.contains(active))) {
    event.preventDefault();
    first.focus();
  }
}

/**
 * After a modal is closed with Esc, the auto-repeat of the same held key would reach the chat tab
 * (where Esc stops the reply). Swallows repeated Esc keydowns until the key is released (or the
 * window loses focus, where the keyup is never seen). A new press after that is not touched.
 */
export function swallowEscapeRepeat(target: Window = window) {
  const onKeydown = (event: KeyboardEvent) => {
    if (event.key !== 'Escape') return;
    if (!event.repeat) {
      // A fresh press: the held key was released without a keyup we saw
      stop();
      return;
    }
    event.preventDefault();
    event.stopImmediatePropagation();
  };
  const onKeyup = (event: KeyboardEvent) => {
    if (event.key === 'Escape') stop();
  };
  const stop = () => {
    target.removeEventListener('keydown', onKeydown, true);
    target.removeEventListener('keyup', onKeyup, true);
    target.removeEventListener('blur', stop);
  };
  target.addEventListener('keydown', onKeydown, true);
  target.addEventListener('keyup', onKeyup, true);
  target.addEventListener('blur', stop);
  return stop;
}

// The element outside every modal that the last modal was opened from. When About replaces
// Third-Party Licenses (or the other way), the focus is inside the old modal, so the new one takes
// over the old one's origin
let origin: Element | null = null;

/**
 * Remembers the element that has the focus now (outside any `[data-modal]`); the returned function
 * gives the focus back to it if it is still in the document (for example the chat input the modal
 * was opened from).
 */
export function rememberFocus(): () => void {
  const active = document.activeElement;
  const previous = active && active.closest('[data-modal]') ? origin : active;
  origin = previous;
  return () => {
    if (previous instanceof HTMLElement && previous !== document.body && previous.isConnected) previous.focus();
  };
}
