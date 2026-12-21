// @vitest-environment jsdom
import { flushSync, mount, unmount } from 'svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import Markdown from './Markdown.svelte';

describe('Markdown.svelte', () => {
  let target: HTMLElement;

  beforeEach(() => {
    vi.useFakeTimers();
    // Advance the clock so the first render counts as "100ms or more since the last one"
    vi.advanceTimersByTime(1000);
    target = document.createElement('div');
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  function mountMarkdown(initial: { text: string; streaming: boolean }, onRender = () => {}) {
    const props = $state({ ...initial, onRender });
    const component = mount(Markdown, { target, props });
    flushSync();
    return { props, component };
  }

  it('renders the text as Markdown right away', () => {
    // Arrange / Act
    const { component } = mountMarkdown({ text: '**a**', streaming: false });

    // Assert
    expect(target.querySelector('.markdown strong')?.textContent).toBe('a');
    unmount(component);
  });

  it('delays rendering of streamed text and then shows the latest text', async () => {
    // Arrange
    const onRender = vi.fn();
    const { props, component } = mountMarkdown({ text: 'a', streaming: true }, onRender);

    // Act
    props.text = 'ab';
    flushSync();
    props.text = 'abc';
    flushSync();
    const beforeTimer = target.textContent?.trim();
    await vi.advanceTimersByTimeAsync(100);

    // Assert
    expect(beforeTimer).toBe('a');
    expect(target.textContent?.trim()).toBe('abc');
    expect(onRender).toHaveBeenCalledTimes(1);
    unmount(component);
  });

  it('renders at once when streaming ends', () => {
    // Arrange
    const { props, component } = mountMarkdown({ text: 'a', streaming: true });
    props.text = 'ab';
    flushSync();

    // Act
    props.text = 'abc';
    props.streaming = false;
    flushSync();

    // Assert
    expect(target.textContent?.trim()).toBe('abc');
    expect(vi.getTimerCount()).toBe(0);
    unmount(component);
  });
});
