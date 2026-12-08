// @vitest-environment jsdom
import { flushSync, mount, unmount } from 'svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { COPIED_MS } from '$ai-chat/copy.ts';
import CopyMarkdownButton from './CopyMarkdownButton.svelte';

describe('CopyMarkdownButton.svelte (CYBERNEURA-DEV-1513)', () => {
  let target: HTMLElement;
  let component: ReturnType<typeof mount> | null = null;
  const writeText = vi.fn<(text: string) => Promise<void>>();

  beforeEach(() => {
    vi.useFakeTimers();
    writeText.mockReset();
    writeText.mockResolvedValue(undefined);
    Object.defineProperty(navigator, 'clipboard', { value: { writeText }, configurable: true });
    target = document.createElement('div');
    document.body.appendChild(target);
  });

  afterEach(() => {
    if (component) unmount(component);
    component = null;
    target.remove();
    vi.useRealTimers();
  });

  async function click(button: HTMLButtonElement) {
    button.click();
    await vi.waitFor(() => expect(writeText).toHaveBeenCalled());
    await Promise.resolve();
    flushSync();
  }

  it('copies the reply as the raw Markdown source', async () => {
    // Arrange
    const text = '## Title\n\n- **bold** item\n\n```ts\nconst a = 1;\n```';
    component = mount(CopyMarkdownButton, { target, props: { text } });
    flushSync();
    const button = target.querySelector('button')!;

    // Act
    await click(button);

    // Assert
    expect(writeText).toHaveBeenCalledWith(text);
  });

  it('shows the check mark for 3 seconds after copying', async () => {
    // Arrange
    component = mount(CopyMarkdownButton, { target, props: { text: 'hi' } });
    flushSync();
    const button = target.querySelector('button')!;
    expect(button.getAttribute('aria-label')).toBe('Copy as Markdown');

    // Act
    await click(button);

    // Assert
    expect(button.classList.contains('copied')).toBe(true);
    expect(button.getAttribute('aria-label')).toBe('Copied');
    vi.advanceTimersByTime(COPIED_MS - 1);
    flushSync();
    expect(button.classList.contains('copied')).toBe(true);
    vi.advanceTimersByTime(1);
    flushSync();
    expect(button.classList.contains('copied')).toBe(false);
    expect(button.getAttribute('aria-label')).toBe('Copy as Markdown');
  });
});
