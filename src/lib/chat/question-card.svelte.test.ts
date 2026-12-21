// @vitest-environment jsdom
import { flushSync, mount, unmount } from 'svelte';
import { describe, expect, it, vi } from 'vitest';
import QuestionCard from './QuestionCard.svelte';
import { parseQuestions } from '$ai-chat/questions.ts';
import type { QuestionItem } from '$ai-chat/types.ts';

const input = {
  title: 'Before I build it',
  questions: [
    { question: 'Which color?', header: 'Color', options: [{ label: 'Red', description: 'warm' }, { label: 'Blue', description: 'cool' }], multiSelect: false },
    { question: 'Which sections?', header: 'Sections', options: [{ label: 'Intro' }, { label: 'Outro' }], multiSelect: true },
  ],
};

function mountCard(decision: QuestionItem['decision'] = null, answers: Record<string, string> = {}) {
  const target = document.createElement('div');
  const onAnswer = vi.fn();
  const item = $state<QuestionItem>({ kind: 'question', requestId: 'r', input, title: 'Before I build it', questions: parseQuestions(input)!, decision, answers });
  const component = mount(QuestionCard, { target, props: { item, onAnswer } });
  flushSync();
  const buttons = () => Array.from(target.querySelectorAll('button'));
  const button = (text: string) => buttons().find((b) => b.getAttribute('aria-label') === text || b.textContent?.includes(text))!;
  return { target, onAnswer, item, component, button };
}

describe('QuestionCard.svelte', () => {
  it('shows the title, headers, options with descriptions and keeps Submit disabled until every question is answered', () => {
    // Arrange
    const { target, button, component } = mountCard();

    // Assert
    expect(target.textContent).toContain('Before I build it');
    expect(target.textContent).toContain('Color');
    expect(target.textContent).toContain('warm');
    expect((button('Submit') as HTMLButtonElement).disabled).toBe(true);
    unmount(component);
  });

  it('shows Decline / Submit as font icons, keeping the names for screen readers and the hover title', () => {
    // Arrange
    const { button, component } = mountCard();

    // Assert
    for (const [name, glyph] of [['Decline', '\u{F073A}'], ['Submit', '\u{F012C}']]) {
      expect(button(name).querySelector('[aria-hidden="true"]')?.getAttribute('data-glyph')).toBe(glyph);
      expect(button(name).textContent?.trim()).toBe('');
      expect(button(name).getAttribute('aria-label')).toBe(name);
      expect(button(name).title).toBe(name);
    }
    unmount(component);
  });

  it('returns the chosen labels (multi-select joined with ", ") when Submit is pressed', () => {
    // Arrange
    const { button, onAnswer, component } = mountCard();

    // Act
    button('Red').click();
    button('Blue').click();
    button('Outro').click();
    button('Intro').click();
    flushSync();
    const enabledBefore = !(button('Submit') as HTMLButtonElement).disabled;
    button('Submit').click();

    // Assert
    expect(enabledBefore).toBe(true);
    expect(onAnswer).toHaveBeenCalledWith({ 'Which color?': 'Blue', 'Which sections?': 'Intro, Outro' });
    unmount(component);
  });

  it('uses typed text as the answer and submits on Enter', () => {
    // Arrange
    const { target, button, onAnswer, component } = mountCard();
    const inputs = target.querySelectorAll('input');

    // Act
    button('Red').click();
    inputs[1].value = 'Appendix';
    inputs[1].dispatchEvent(new Event('input', { bubbles: true }));
    flushSync();
    inputs[1].dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));

    // Assert
    expect(onAnswer).toHaveBeenCalledWith({ 'Which color?': 'Red', 'Which sections?': 'Appendix' });
    unmount(component);
  });

  it('keeps the Other text dimmed and unsent after an option is clicked, and uses it again when the box is clicked', () => {
    // Arrange
    const { target, button, onAnswer, component } = mountCard();
    document.body.append(target);
    const other = target.querySelectorAll('input')[0];
    button('Intro').click();
    other.value = 'Green';
    other.dispatchEvent(new Event('input', { bubbles: true }));
    flushSync();

    // Act
    button('Blue').click();
    flushSync();
    const keptValue = other.value;
    const dimmed = other.classList.contains('text-[#666]');
    other.focus();
    flushSync();
    button('Submit').click();
    other.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
    other.click();
    flushSync();
    const dimmedAfterClick = other.classList.contains('text-[#666]');
    button('Submit').click();

    // Assert
    expect(keptValue).toBe('Green');
    expect(dimmed).toBe(true);
    expect(dimmedAfterClick).toBe(false);
    expect(button('Blue').getAttribute('aria-pressed')).toBe('false');
    expect(onAnswer).toHaveBeenNthCalledWith(1, { 'Which color?': 'Blue', 'Which sections?': 'Intro' });
    expect(onAnswer).toHaveBeenNthCalledWith(2, { 'Which color?': 'Blue', 'Which sections?': 'Intro' });
    expect(onAnswer).toHaveBeenNthCalledWith(3, { 'Which color?': 'Green', 'Which sections?': 'Intro' });
    unmount(component);
    target.remove();
  });

  it('sends the edited text when the dimmed Other text is edited after tabbing into it', () => {
    // Arrange
    const { target, button, onAnswer, component } = mountCard();
    const other = target.querySelectorAll('input')[0];
    button('Intro').click();
    other.value = 'Green';
    other.dispatchEvent(new Event('input', { bubbles: true }));
    flushSync();
    button('Blue').click();
    flushSync();

    // Act
    other.value = `${other.value}!`;
    other.dispatchEvent(new Event('input', { bubbles: true }));
    flushSync();
    button('Submit').click();

    // Assert
    expect(other.classList.contains('text-[#666]')).toBe(false);
    expect(button('Blue').getAttribute('aria-pressed')).toBe('false');
    expect(onAnswer).toHaveBeenCalledWith({ 'Which color?': 'Green!', 'Which sections?': 'Intro' });
    unmount(component);
  });

  it('does not submit with the Enter that confirms an IME conversion', () => {
    // Arrange
    const { target, button, onAnswer, component } = mountCard();
    const inputs = target.querySelectorAll('input');
    button('Red').click();
    inputs[1].value = 'ふろく';
    inputs[1].dispatchEvent(new Event('input', { bubbles: true }));
    flushSync();

    // Act
    inputs[1].dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', isComposing: true, bubbles: true }));
    inputs[1].dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', keyCode: 229, bubbles: true }));

    // Assert
    expect(onAnswer).not.toHaveBeenCalled();
    unmount(component);
  });

  it('keeps number input as a string and submits it', () => {
    // Arrange
    const raw = { questions: [{ question: 'How many?', header: 'Count', kind: 'number', min: 1, max: 5, defaultValue: 2, unit: 'px' }] };
    const target = document.createElement('div');
    const onAnswer = vi.fn();
    const item = $state<QuestionItem>({ kind: 'question', requestId: 'r', input: raw, title: '', questions: parseQuestions(raw)!, decision: null, answers: {} });
    const component = mount(QuestionCard, { target, props: { item, onAnswer } });
    flushSync();
    const input = target.querySelector('input')!;
    const submit = () => Array.from(target.querySelectorAll('button')).find((b) => b.getAttribute('aria-label') === 'Submit') as HTMLButtonElement;

    // Act
    const startsWithDefault = input.value;
    input.value = '4';
    input.dispatchEvent(new Event('input', { bubbles: true }));
    flushSync();
    submit().click();

    // Assert
    expect(startsWithDefault).toBe('2');
    expect(input.type).toBe('number');
    expect(target.textContent).toContain('px');
    expect(onAnswer).toHaveBeenCalledWith({ 'How many?': '4' });
    unmount(component);
  });

  it('declines with null', () => {
    // Arrange
    const { button, onAnswer, component } = mountCard();

    // Act
    button('Decline').click();

    // Assert
    expect(onAnswer).toHaveBeenCalledWith(null);
    unmount(component);
  });

  it('shows the answers without buttons once answered', () => {
    // Arrange / Act
    const { target, component } = mountCard('answered', { 'Which color?': 'Blue', 'Which sections?': 'Intro' });

    // Assert
    expect(target.querySelectorAll('button')).toHaveLength(0);
    expect(target.querySelectorAll('input')).toHaveLength(0);
    expect(target.textContent).toContain('Blue');
    expect(target.textContent).toContain('answered');
    unmount(component);
  });
});
