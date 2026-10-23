// @vitest-environment jsdom
import { describe, expect, it } from 'vitest';
import { FIND_MAX_MATCHES, findMatches } from './find';

function log(html: string): HTMLElement {
  const container = document.createElement('div');
  container.innerHTML = html;
  return container;
}

describe('findMatches', () => {
  it('finds every match, ignoring case', () => {
    // Arrange
    const root = log('<div>Build the app. Then build it again.</div><div>BUILD</div>');

    // Act
    const { ranges, truncated } = findMatches(root, 'build');

    // Assert
    expect(ranges.map((range) => range.toString())).toEqual(['Build', 'build', 'BUILD']);
    expect(truncated).toBe(false);
  });

  it('matches across inline elements within one item', () => {
    // Arrange
    const root = log('<div><p>run <code>pnpm</code> build</p></div>');

    // Act
    const { ranges } = findMatches(root, 'run pnpm build');

    // Assert
    expect(ranges).toHaveLength(1);
    expect(ranges[0].toString()).toBe('run pnpm build');
    expect(ranges[0].startContainer.textContent).toBe('run ');
    expect(ranges[0].endContainer.textContent).toBe(' build');
  });

  it('does not match across two items', () => {
    // Arrange
    const root = log('<div>foo</div><div>bar</div>');

    // Act
    const { ranges } = findMatches(root, 'foobar');

    // Assert
    expect(ranges).toHaveLength(0);
  });

  it('does not match across a line break or a paragraph boundary', () => {
    // Arrange
    const root = log('<div><p>foo<br>bar</p><p>baz</p>qux</div>');

    // Act
    const across = ['foobar', 'barbaz', 'bazqux'].map((query) => findMatches(root, query).ranges.length);
    const within = findMatches(root, 'bar').ranges.map((range) => range.toString());

    // Assert
    expect(across).toEqual([0, 0, 0]);
    expect(within).toEqual(['bar']);
  });

  it('ends a match at the end of a text node, not at the start of the next one', () => {
    // Arrange
    const root = log('<div><b>ab</b><i>cd</i></div>');

    // Act
    const { ranges } = findMatches(root, 'ab');

    // Assert
    expect(ranges).toHaveLength(1);
    expect(ranges[0].endContainer.textContent).toBe('ab');
    expect(ranges[0].endOffset).toBe(2);
  });

  it('skips the contents of closed details but searches their summary', () => {
    // Arrange
    const root = log(
      '<details><summary>Bash ls target</summary><pre>target hidden</pre></details>' +
        '<details open><summary>Read</summary><pre>target shown</pre></details>',
    );

    // Act
    const { ranges } = findMatches(root, 'target');

    // Assert
    expect(ranges.map((range) => range.startContainer.textContent)).toEqual(['Bash ls target', 'target shown']);
  });

  it('skips decorations hidden from assistive technology', () => {
    // Arrange
    const root = log('<div><span aria-hidden="true">working</span><span>working</span></div>');

    // Act
    const { ranges } = findMatches(root, 'working');

    // Assert
    expect(ranges).toHaveLength(1);
  });

  it('skips items marked as not part of the conversation', () => {
    // Arrange
    const root = log('<div>resume me</div><div data-find-ignore>Resume a previous session</div>');

    // Act
    const { ranges } = findMatches(root, 'resume');

    // Assert
    expect(ranges.map((range) => range.toString())).toEqual(['resume']);
  });

  it('skips marked elements inside an item', () => {
    // Arrange
    const root = log('<div>success · 1 turns<span data-find-ignore> · 10 seconds ago</span></div>');

    // Act
    const { ranges } = findMatches(root, 'seconds ago');

    // Assert
    expect(ranges).toEqual([]);
  });

  it('treats the query as plain text, not a regular expression', () => {
    // Arrange
    const root = log('<div>a.c abc (x)</div>');

    // Act
    const dot = findMatches(root, 'a.c').ranges.map((range) => range.toString());
    const paren = findMatches(root, '(x)').ranges.map((range) => range.toString());

    // Assert
    expect(dot).toEqual(['a.c']);
    expect(paren).toEqual(['(x)']);
  });

  it('keeps offsets right after characters whose lowercase has a different length', () => {
    // Arrange
    const root = log('<div>İİ target</div>');

    // Act
    const { ranges } = findMatches(root, 'target');

    // Assert
    expect(ranges[0].toString()).toBe('target');
  });

  it('returns nothing for an empty query', () => {
    expect(findMatches(log('<div>abc</div>'), '').ranges).toHaveLength(0);
  });

  it('stops at the maximum number of matches', () => {
    // Arrange
    const root = log(`<div>${'a'.repeat(FIND_MAX_MATCHES + 10)}</div>`);

    // Act
    const { ranges, truncated } = findMatches(root, 'a');

    // Assert
    expect(ranges).toHaveLength(FIND_MAX_MATCHES);
    expect(truncated).toBe(true);
  });
});
