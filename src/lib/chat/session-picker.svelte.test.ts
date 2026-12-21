// @vitest-environment jsdom
import { flushSync, mount, unmount } from 'svelte';
import { describe, expect, it, vi } from 'vitest';
import SessionPicker from './SessionPicker.svelte';
import type { SessionSummary } from '$ai-chat/types.ts';
import type { SavedSessionSummaries } from './session-summaries';

const SESSIONS: SessionSummary[] = [
  { id: 'dead1234-0000-4000-8000-000000000001', title: 'Fix the login form', updatedAt: 300 },
  { id: '0a1b2c3d-1111-4111-8111-000000000002', title: 'タブの復元を追加する', updatedAt: 200 },
  { id: 'ffee0011-2222-4222-8222-000000000003', title: '', updatedAt: null },
];

function mountPicker(options: { disabled?: boolean; summaries?: SavedSessionSummaries } = {}) {
  const target = document.createElement('div');
  // Focus can only move to elements attached to the document
  document.body.appendChild(target);
  const handlers = { onResume: vi.fn(), onLeave: vi.fn() };
  const props = $state({ sessions: SESSIONS, summaries: options.summaries, disabled: options.disabled ?? false, ...handlers });
  const component = mount(SessionPicker, { target, props });
  flushSync();
  const input = target.querySelector('input') as HTMLInputElement;
  const rows = () => Array.from(target.querySelectorAll('button'));
  const titles = () => rows().map((row) => row.querySelector('[data-annotate="past-session-title"]')?.textContent);
  const type = (value: string) => {
    input.value = value;
    input.dispatchEvent(new Event('input', { bubbles: true }));
    flushSync();
  };
  const press = (key: string, init: KeyboardEventInit = {}) => {
    const event = new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true, ...init });
    input.dispatchEvent(event);
    flushSync();
    return event;
  };
  const current = () => rows().findIndex((row) => row.getAttribute('aria-current') === 'true');
  const destroy = () => {
    unmount(component);
    target.remove();
  };
  return { target, component, props, handlers, input, rows, titles, type, press, current, destroy };
}

describe('SessionPicker.svelte', () => {
  it('lists every session with its short ID, and the full ID as the tooltip', () => {
    // Arrange / Act
    const { target, titles, rows, destroy } = mountPicker();

    // Assert
    expect(titles()).toEqual(['Fix the login form', 'タブの復元を追加する', '(untitled)']);
    expect(rows()[0].textContent).toContain('dead1234');
    expect(rows()[0].textContent).not.toContain('dead1234-');
    expect(target.querySelector('[title="dead1234-0000-4000-8000-000000000001"]')).not.toBeNull();
    expect(target.querySelector('[data-annotate="past-sessions-count"]')).toBeNull();
    destroy();
  });

  it('narrows the list as the filter is typed and shows the count', () => {
    // Arrange
    const { target, titles, type, destroy } = mountPicker();

    // Act
    type('復元');

    // Assert
    expect(titles()).toEqual(['タブの復元を追加する']);
    expect(target.querySelector('[data-annotate="past-sessions-count"]')?.textContent).toBe('1/3');

    // Act: clearing it brings everything back
    type('');

    // Assert
    expect(titles()).toHaveLength(3);
    expect(target.querySelector('[data-annotate="past-sessions-count"]')).toBeNull();
    destroy();
  });

  it('narrows to the session of a pasted UUID', () => {
    // Arrange
    const { titles, type, destroy } = mountPicker();

    // Act
    type('claude --resume FFEE0011-2222-4222-8222-000000000003');

    // Assert
    expect(titles()).toEqual(['(untitled)']);
    destroy();
  });

  it('says so when nothing matches, and Enter resumes nothing', () => {
    // Arrange
    const { target, rows, type, press, handlers, destroy } = mountPicker();

    // Act
    type('no such session');
    press('Enter');

    // Assert
    expect(rows()).toHaveLength(0);
    expect(target.textContent).toContain('No matching sessions');
    expect(target.querySelector('[data-annotate="past-sessions-count"]')?.textContent).toBe('0/3');
    expect(handlers.onResume).not.toHaveBeenCalled();
    destroy();
  });

  it('resumes the clicked session', () => {
    // Arrange
    const { rows, handlers, destroy } = mountPicker();

    // Act
    rows()[1].click();

    // Assert
    expect(handlers.onResume).toHaveBeenCalledExactlyOnceWith('0a1b2c3d-1111-4111-8111-000000000002');
    destroy();
  });

  it('resumes the first match with Enter', () => {
    // Arrange
    const { type, press, handlers, destroy } = mountPicker();
    type('0a1b');

    // Act
    const event = press('Enter');

    // Assert
    expect(handlers.onResume).toHaveBeenCalledExactlyOnceWith('0a1b2c3d-1111-4111-8111-000000000002');
    expect(event.defaultPrevented).toBe(true);
    destroy();
  });

  it('moves the selection with the arrow keys without leaving the list, and Enter resumes it', () => {
    // Arrange
    const { input, press, current, handlers, destroy } = mountPicker();
    input.focus();
    flushSync();

    // Act / Assert
    expect(current()).toBe(0);
    press('ArrowUp');
    expect(current()).toBe(0);
    press('ArrowDown');
    press('ArrowDown');
    expect(current()).toBe(2);
    press('ArrowDown');
    expect(current()).toBe(2);
    press('ArrowUp');
    expect(current()).toBe(1);

    // Act
    press('Enter');

    // Assert
    expect(handlers.onResume).toHaveBeenCalledExactlyOnceWith('0a1b2c3d-1111-4111-8111-000000000002');
    destroy();
  });

  it('goes back to the first match when the filter changes', () => {
    // Arrange
    const { input, type, press, current, handlers, destroy } = mountPicker();
    input.focus();
    press('ArrowDown');
    press('ArrowDown');

    // Act
    type('o');
    press('Enter');

    // Assert: the selection is back at the top
    expect(current()).toBe(0);
    expect(handlers.onResume).toHaveBeenCalledExactlyOnceWith('dead1234-0000-4000-8000-000000000001');
    destroy();
  });

  it('marks the selected row only while the filter has the focus', () => {
    // Arrange
    const { input, current, destroy } = mountPicker();

    // Assert: in the list shown at startup, the first row does not look selected
    expect(current()).toBe(-1);

    // Act
    input.focus();
    flushSync();

    // Assert
    expect(current()).toBe(0);

    // Act
    input.blur();
    flushSync();

    // Assert
    expect(current()).toBe(-1);
    destroy();
  });

  it('brings the selected row into view, so that Enter never resumes a row that is not shown', () => {
    // Arrange: jsdom does not compute layout, so pretend the list is 100px and rows are laid out 30px each
    const { target, input, rows, type, press, destroy } = mountPicker();
    const list = target.querySelector('.overflow-y-auto') as HTMLDivElement;
    const rect = (top: number, height: number) => ({ top, bottom: top + height }) as DOMRect;
    list.getBoundingClientRect = () => rect(0, 100);
    rows().forEach((row, index) => (row.getBoundingClientRect = () => rect(index * 30 - list.scrollTop, 30)));
    list.scrollTop = 60;

    // Act: scroll down, then enter the field (the selected row is the first one, hidden above)
    input.focus();
    flushSync();

    // Assert
    expect(list.scrollTop).toBe(0);

    // Act: there is no 4th row, so up to the 3rd. The bottom of the 3rd row (90px) fits within 100px
    press('ArrowDown');
    press('ArrowDown');

    // Assert
    expect(list.scrollTop).toBe(0);

    // Act: if the list is only 50px, scroll to the bottom of the 3rd row
    list.getBoundingClientRect = () => rect(0, 50);
    press('ArrowUp');
    press('ArrowDown');

    // Assert
    expect(list.scrollTop).toBe(40);

    // Act: changing the filter goes back to the top, along with the selection
    type('o');

    // Assert
    expect(list.scrollTop).toBe(0);
    destroy();
  });

  it('does not resume with the Enter that confirms an IME conversion', () => {
    // Arrange
    const { type, press, handlers, destroy } = mountPicker();
    type('ふくげん');

    // Act
    press('Enter', { isComposing: true });
    press('Enter', { keyCode: 229 });

    // Assert
    expect(handlers.onResume).not.toHaveBeenCalled();
    destroy();
  });

  it('does not resume while the tab is starting a session', () => {
    // Arrange
    const { rows, press, handlers, destroy } = mountPicker({ disabled: true });

    // Act
    press('Enter');

    // Assert
    expect(rows().every((row) => row.disabled)).toBe(true);
    expect(handlers.onResume).not.toHaveBeenCalled();
    destroy();
  });

  it('clears the filter with Escape first, then hands the focus back, without letting the key out', () => {
    // Arrange
    const { input, titles, type, press, handlers, destroy } = mountPicker();
    // The chat tab receives Esc on window (Svelte handles events together at the mount target, so check outside of that)
    const outside = vi.fn();
    window.addEventListener('keydown', outside);
    type('login');

    // Act
    const first = press('Escape');

    // Assert
    expect(input.value).toBe('');
    expect(titles()).toHaveLength(3);
    expect(handlers.onLeave).not.toHaveBeenCalled();
    expect(first.defaultPrevented).toBe(true);

    // Act
    press('Escape');

    // Assert
    expect(handlers.onLeave).toHaveBeenCalledOnce();
    expect(outside).not.toHaveBeenCalled();
    window.removeEventListener('keydown', outside);
    destroy();
  });

  it('leaves keys with a modifier alone', () => {
    // Arrange
    const { press, handlers, destroy } = mountPicker();

    // Act
    const event = press('Enter', { metaKey: true });

    // Assert
    expect(handlers.onResume).not.toHaveBeenCalled();
    expect(event.defaultPrevented).toBe(false);
    destroy();
  });

  it('focuses the filter on request', () => {
    // Arrange
    const { component, input, destroy } = mountPicker();

    // Act
    component.focusFilter();

    // Assert
    expect(document.activeElement).toBe(input);
    destroy();
  });

  it('keeps the selection inside the list when the sessions are reloaded with fewer rows', () => {
    // Arrange
    const { input, props, press, current, handlers, destroy } = mountPicker();
    input.focus();
    press('ArrowDown');
    press('ArrowDown');

    // Act
    props.sessions = SESSIONS.slice(0, 2);
    flushSync();
    press('Enter');

    // Assert
    expect(current()).toBe(1);
    expect(handlers.onResume).toHaveBeenCalledExactlyOnceWith('0a1b2c3d-1111-4111-8111-000000000002');
    destroy();
  });

  it('shows the saved tab name instead of the title, with the summary under it and the title as the tooltip', () => {
    // Arrange
    const summaries = new Map([['dead1234-0000-4000-8000-000000000001', { title: 'ログイン修正', summary: 'ログインフォームの検証を直した', updatedAt: 1 }]]);

    // Act
    const { target, titles, destroy } = mountPicker({ summaries });

    // Assert
    expect(titles()).toEqual(['ログイン修正', 'タブの復元を追加する', '(untitled)']);
    const summaryRows = Array.from(target.querySelectorAll('[data-annotate="past-session-summary"]'));
    expect(summaryRows.map((row) => row.textContent)).toEqual(['ログインフォームの検証を直した']);
    expect(target.querySelector('[data-annotate="past-session-title"]')?.getAttribute('title')).toBe('Fix the login form');
    destroy();
  });

  it('keeps the title when only a summary was saved', () => {
    // Arrange
    const summaries = new Map([['0a1b2c3d-1111-4111-8111-000000000002', { title: '', summary: '復元の作業', updatedAt: 1 }]]);

    // Act
    const { titles, target, destroy } = mountPicker({ summaries });

    // Assert
    expect(titles()[1]).toBe('タブの復元を追加する');
    expect(target.querySelectorAll('[data-annotate="past-session-title"]')[1].hasAttribute('title')).toBe(false);
    destroy();
  });

  it('filters by the saved summary', () => {
    // Arrange
    const summaries = new Map([['ffee0011-2222-4222-8222-000000000003', { title: 'ケーブル購入報告', summary: 'USB ケーブル', updatedAt: 1 }]]);
    const { titles, type, destroy } = mountPicker({ summaries });

    // Act
    type('usb');

    // Assert
    expect(titles()).toEqual(['ケーブル購入報告']);
    destroy();
  });

  it('keeps the selected session when a summary arriving during the filter adds a match above it', () => {
    // Arrange
    const { input, props, press, type, handlers, destroy } = mountPicker({ summaries: new Map() });
    input.focus();
    type('復元');
    press('ArrowDown');

    // Act: a summary containing the filter word arrives for the session in the row above
    props.summaries = new Map([['dead1234-0000-4000-8000-000000000001', { title: '復元の調査', summary: '', updatedAt: 1 }]]);
    flushSync();
    press('Enter');

    // Assert
    expect(handlers.onResume).toHaveBeenCalledExactlyOnceWith('0a1b2c3d-1111-4111-8111-000000000002');
    destroy();
  });

  it('keeps the first match selected without the arrow keys when a summary adds a match above it', () => {
    // Arrange
    const { input, props, press, type, handlers, destroy } = mountPicker({ summaries: new Map() });
    input.focus();
    type('復元');

    // Act
    props.summaries = new Map([['dead1234-0000-4000-8000-000000000001', { title: '復元の調査', summary: '', updatedAt: 1 }]]);
    flushSync();
    press('Enter');

    // Assert
    expect(handlers.onResume).toHaveBeenCalledExactlyOnceWith('0a1b2c3d-1111-4111-8111-000000000002');
    destroy();
  });
});
