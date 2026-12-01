// @vitest-environment jsdom
import { flushSync, mount, unmount } from 'svelte';
import { afterEach, describe, expect, it, vi } from 'vitest';
import ChatMenu from './ChatMenu.svelte';
import type { ModelChoice } from '$ai-chat/types.ts';

const MODELS: ModelChoice[] = [
  { value: 'opus', label: 'opus' },
  { value: 'sonnet', label: 'sonnet' },
];

type Overrides = Partial<{
  models: ModelChoice[];
  model: string;
  modelDisabled: boolean;
  summaryBar: boolean;
  summaryAvailable: boolean;
  showRestart: boolean;
  restartLabel: string;
  restartDisabled: boolean;
}>;

let mounted: { component: ReturnType<typeof mount>; target: HTMLElement }[] = [];

function mountMenu(overrides: Overrides = {}) {
  const target = document.createElement('div');
  document.body.appendChild(target);
  const handlers = { onModelChange: vi.fn(), onToggleSummaryBar: vi.fn(), onRestart: vi.fn() };
  const props = $state({
    models: MODELS,
    model: '',
    summaryBar: false,
    summaryAvailable: true,
    showRestart: true,
    restartLabel: 'Restart',
    ...overrides,
    ...handlers,
  });
  const component = mount(ChatMenu, { target, props });
  flushSync();
  mounted.push({ component, target });
  const trigger = () => target.querySelector('button[aria-haspopup="menu"]') as HTMLButtonElement;
  const open = () => {
    trigger().click();
    flushSync();
  };
  const menu = () => target.querySelector('[role="menu"]');
  const items = () => Array.from(target.querySelectorAll<HTMLButtonElement>('[role="menu"] button'));
  const item = (label: string) => items().find((b) => b.textContent?.trim() === label || b.textContent?.trim() === `✓ ${label}`) as HTMLButtonElement;
  return { target, props, handlers, trigger, open, menu, items, item };
}

afterEach(() => {
  mounted.forEach(({ component, target }) => {
    unmount(component);
    target.remove();
  });
  mounted = [];
});

describe('ChatMenu.svelte', () => {
  it('is closed at first and opens on the ⋮ button with the three groups of items', () => {
    // Arrange
    const { trigger, open, menu, items } = mountMenu({ model: 'sonnet', summaryBar: true });

    // Assert (closed)
    expect(menu()).toBeNull();
    expect(trigger().getAttribute('aria-expanded')).toBe('false');

    // Act
    open();

    // Assert (open)
    expect(trigger().getAttribute('aria-expanded')).toBe('true');
    expect(items().map((b) => b.textContent?.replace(/\s+/g, ' ').trim())).toEqual([
      '✓ Show summary bar',
      'default model',
      'opus',
      '✓ sonnet',
      'Restart',
    ]);
    expect(items().map((b) => b.getAttribute('role'))).toEqual(['menuitemcheckbox', 'menuitemradio', 'menuitemradio', 'menuitemradio', 'menuitem']);
    expect(items()[3].getAttribute('aria-checked')).toBe('true');
    expect(items()[1].getAttribute('aria-checked')).toBe('false');
  });

  it('reports the chosen model and closes', () => {
    // Arrange
    const { open, item, menu, handlers } = mountMenu({ model: '' });
    open();

    // Act
    item('opus').click();
    flushSync();

    // Assert
    expect(handlers.onModelChange).toHaveBeenCalledWith('opus');
    expect(menu()).toBeNull();
  });

  it('offers "default model" as the empty value', () => {
    // Arrange
    const { open, item, handlers } = mountMenu({ model: 'opus' });
    open();

    // Act
    item('default model').click();

    // Assert
    expect(handlers.onModelChange).toHaveBeenCalledWith('');
  });

  it('shows a model that is not in the list as the checked one', () => {
    // Arrange / Act
    const { open, items } = mountMenu({ model: 'claude-opus-5-5' });
    open();

    // Assert
    const checked = items().filter((b) => b.getAttribute('aria-checked') === 'true');
    expect(checked.map((b) => b.textContent?.replace(/\s+/g, ' ').trim())).toEqual(['✓ claude-opus-5-5']);
  });

  it('hides the model items when the agent has no models (Codex)', () => {
    // Arrange / Act
    const { open, items, target } = mountMenu({ models: [] });
    open();

    // Assert
    expect(target.textContent).not.toContain('Model');
    expect(items().map((b) => b.getAttribute('role'))).toEqual(['menuitemcheckbox', 'menuitem']);
  });

  it('toggles the summary bar and closes', () => {
    // Arrange
    const { open, item, menu, handlers } = mountMenu({ summaryBar: false });
    open();

    // Act
    item('Show summary bar').click();
    flushSync();

    // Assert
    expect(handlers.onToggleSummaryBar).toHaveBeenCalledTimes(1);
    expect(menu()).toBeNull();
  });

  it('keeps the summary item but disables it when summaries are not enabled', () => {
    // Arrange
    const { open, item, handlers } = mountMenu({ summaryAvailable: false });
    open();

    // Act
    const summary = item('Show summary bar');
    summary.click();

    // Assert
    expect(summary.disabled).toBe(true);
    expect(summary.title).toContain('config.yaml');
    expect(handlers.onToggleSummaryBar).not.toHaveBeenCalled();
  });

  it('runs Restart with the given label, and respects the disabled state', () => {
    // Arrange
    const { open, item, handlers, props } = mountMenu({ restartLabel: 'Start' });
    open();

    // Act
    item('Start').click();
    flushSync();

    // Assert
    expect(handlers.onRestart).toHaveBeenCalledTimes(1);

    // Act (disabled)
    props.restartDisabled = true;
    open();
    const restart = item('Start');
    restart.click();

    // Assert
    expect(restart.disabled).toBe(true);
    expect(handlers.onRestart).toHaveBeenCalledTimes(1);
  });

  it('hides Restart while a persistent session can be reconnected', () => {
    // Arrange / Act
    const { open, item } = mountMenu({ showRestart: false });
    open();

    // Assert
    expect(item('Restart')).toBeUndefined();
  });

  it('closes on Escape and on a mousedown outside, but not on one inside', () => {
    // Arrange
    const { open, menu, target } = mountMenu();
    open();

    // Act (inside)
    menu()!.dispatchEvent(new MouseEvent('mousedown', { bubbles: true }));
    flushSync();

    // Assert
    expect(menu()).not.toBeNull();

    // Act (outside)
    document.body.dispatchEvent(new MouseEvent('mousedown', { bubbles: true }));
    flushSync();

    // Assert
    expect(menu()).toBeNull();

    // Act (Escape)
    open();
    expect(menu()).not.toBeNull();
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
    flushSync();

    // Assert
    expect(menu()).toBeNull();
    expect(target.querySelector('button[aria-haspopup="menu"]')?.getAttribute('aria-expanded')).toBe('false');
  });

  it('moves focus to the first item when opened, and along the enabled items with the arrow keys', () => {
    // Arrange
    const { open, items } = mountMenu({ summaryAvailable: false });
    const key = (name: string) => {
      document.activeElement?.dispatchEvent(new KeyboardEvent('keydown', { key: name, bubbles: true }));
      flushSync();
    };

    // Act
    open();

    // Assert: the disabled summary item is skipped
    expect(document.activeElement).toBe(items()[1]);

    // Act / Assert: down, down, up, End, Home, and wrapping at both ends
    key('ArrowDown');
    expect(document.activeElement).toBe(items()[2]);
    key('ArrowDown');
    expect(document.activeElement).toBe(items()[3]);
    key('ArrowUp');
    expect(document.activeElement).toBe(items()[2]);
    key('End');
    expect(document.activeElement).toBe(items()[4]);
    key('ArrowDown');
    expect(document.activeElement).toBe(items()[1]);
    key('ArrowUp');
    expect(document.activeElement).toBe(items()[4]);
    key('Home');
    expect(document.activeElement).toBe(items()[1]);
  });

  it('returns focus to the ⋮ button when closed with Escape or by choosing an item', () => {
    // Arrange
    const { open, item, trigger, menu } = mountMenu();
    open();

    // Act (Escape)
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
    flushSync();

    // Assert
    expect(menu()).toBeNull();
    expect(document.activeElement).toBe(trigger());

    // Act (choose)
    open();
    item('opus').click();
    flushSync();

    // Assert
    expect(menu()).toBeNull();
    expect(document.activeElement).toBe(trigger());
  });

  it('closes when the focus leaves the menu (Tab out), without moving the focus back', () => {
    // Arrange
    const { open, menu, target } = mountMenu();
    const outside = document.createElement('button');
    document.body.appendChild(outside);
    open();

    // Act: focus moves from an item to a button outside the menu
    outside.focus();
    target.querySelector('[role="menu"]')?.dispatchEvent(new FocusEvent('focusout', { bubbles: true, relatedTarget: outside }));
    flushSync();

    // Assert
    expect(menu()).toBeNull();
    expect(document.activeElement).toBe(outside);
    outside.remove();
  });

  it('closes again when the ⋮ button is pressed a second time', () => {
    // Arrange
    const { open, menu } = mountMenu();
    open();

    // Act
    open();

    // Assert
    expect(menu()).toBeNull();
  });
});
