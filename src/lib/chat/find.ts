// Text search within the chat conversation (Cmd+F).
// WKWebView has no find-in-page, so we search ourselves. Matches are returned as Ranges, and
// the caller paints them (CSS Custom Highlight API). The DOM is not touched.

// The webview keeps Ranges updated as the DOM changes, so do not create hundreds of thousands of them for a one-character search
export const FIND_MAX_MATCHES = 5000;

export type FindResult = {
  ranges: Range[];
  // Cut off at FIND_MAX_MATCHES
  truncated: boolean;
};

// Name registered with the CSS Custom Highlight API (must match ::highlight() in app.css)
const FIND_HIGHLIGHT = 'chat-find';
const FIND_CURRENT_HIGHLIGHT = 'chat-find-current';

// There is one registration for the whole page, so remember who (which tab) painted last.
// If a closed tab stayed as the owner, its Ranges would keep holding the DOM of the removed conversation
let highlightOwner: unknown = null;

function highlightRegistry(): HighlightRegistry | null {
  return typeof CSS !== 'undefined' && 'highlights' in CSS && typeof Highlight !== 'undefined' ? CSS.highlights : null;
}

// Paint the matches. Does nothing in a webview without the API (counting and moving still work on the caller's side)
export function paintHighlights(owner: unknown, ranges: Range[], current: Range | undefined): void {
  const registry = highlightRegistry();
  if (!registry) return;
  highlightOwner = owner;
  registry.set(FIND_HIGHLIGHT, new Highlight(...ranges));
  if (current) registry.set(FIND_CURRENT_HIGHLIGHT, new Highlight(current));
  else registry.delete(FIND_CURRENT_HIGHLIGHT);
}

// Clear what owner painted, if it is still there (do not touch it if another tab has repainted since)
export function clearHighlights(owner: unknown): void {
  const registry = highlightRegistry();
  if (!registry || highlightOwner !== owner) return;
  highlightOwner = null;
  registry.delete(FIND_HIGHLIGHT);
  registry.delete(FIND_CURRENT_HIGHLIGHT);
}

// Escape regular expression special characters
function escapeRegExp(text: string): string {
  return text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
}

// Elements that do not break the flow of text. At the boundary of any other element (paragraphs, lists, <br>, etc.), matches are not joined
const INLINE_TAGS = new Set([
  'A', 'ABBR', 'B', 'BDI', 'BDO', 'CITE', 'CODE', 'DEL', 'DFN', 'EM', 'I', 'INS', 'KBD',
  'MARK', 'Q', 'S', 'SAMP', 'SMALL', 'SPAN', 'STRONG', 'SUB', 'SUP', 'TIME', 'U', 'VAR',
]);

// The nearest block element containing node
function blockOf(node: Node, unit: Element): Element {
  let element = node.parentElement;
  while (element && element !== unit && INLINE_TAGS.has(element.tagName)) element = element.parentElement;
  return element ?? unit;
}

// Whether the text is not shown on screen. The contents of a closed <details> (other than summary) and decorations not meant for screen readers (aria-hidden) are not searched
function isHidden(node: Node, root: Node): boolean {
  let child: Node = node;
  for (let element = node.parentElement; element && element !== root; element = element.parentElement) {
    if (element.getAttribute('aria-hidden') === 'true' || element.hasAttribute('data-find-ignore')) return true;
    if (element instanceof HTMLDetailsElement && !element.open && !(child instanceof HTMLElement && child.tagName === 'SUMMARY')) {
      return true;
    }
    child = element;
  }
  return false;
}

// For each child element of root (a conversation item), join the visible text and search for query.
// Elements with data-find-ignore (the list of past sessions, the working indicator, the relative time of a reply) are not part of the conversation, so they are not searched.
// No match spans items, paragraphs or <br> (a newline is put at the boundary; the search field is one line, so no match contains a newline).
// Case-insensitive
export function findMatches(root: Element, query: string): FindResult {
  const ranges: Range[] = [];
  if (!query) return { ranges, truncated: false };
  // Comparing lowercased copies shifts offsets for characters whose length changes, like İ, so search with a regular expression
  const pattern = new RegExp(escapeRegExp(query), 'giu');
  const document = root.ownerDocument;

  for (const unit of Array.from(root.children)) {
    if (unit.hasAttribute('data-find-ignore')) continue;
    const nodes: Text[] = [];
    // Where the text of nodes[i] starts in the joined string
    const starts: number[] = [];
    let text = '';
    let lastBlock: Element | null = null;
    const walker = document.createTreeWalker(unit, NodeFilter.SHOW_TEXT | NodeFilter.SHOW_ELEMENT);
    for (let node = walker.nextNode(); node; node = walker.nextNode()) {
      if (node.nodeType === Node.ELEMENT_NODE) {
        if ((node as Element).tagName === 'BR') text += '\n';
        continue;
      }
      const value = (node as Text).data;
      if (!value || isHidden(node, root)) continue;
      const block = blockOf(node, unit);
      if (lastBlock && block !== lastBlock) text += '\n';
      lastBlock = block;
      nodes.push(node as Text);
      starts.push(text.length);
      text += value;
    }
    if (!text) continue;

    // Map the match's start and end offsets back to a text node and a position within it
    let nodeIndex = 0;
    const locate = (offset: number, isEnd: boolean): [Text, number] => {
      while (
        nodeIndex + 1 < nodes.length &&
        (isEnd ? starts[nodeIndex + 1] < offset : starts[nodeIndex + 1] <= offset)
      ) {
        nodeIndex++;
      }
      return [nodes[nodeIndex], offset - starts[nodeIndex]];
    };

    pattern.lastIndex = 0;
    for (let match = pattern.exec(text); match; match = pattern.exec(text)) {
      if (match[0].length === 0) {
        pattern.lastIndex++;
        continue;
      }
      if (ranges.length >= FIND_MAX_MATCHES) return { ranges, truncated: true };
      const range = document.createRange();
      const [startNode, startOffset] = locate(match.index, false);
      range.setStart(startNode, startOffset);
      const [endNode, endOffset] = locate(match.index + match[0].length, true);
      range.setEnd(endNode, endOffset);
      ranges.push(range);
    }
  }
  return { ranges, truncated: false };
}

// Scroll the ancestors up to stop until range is visible (including inner scrolling, like the <pre> of a tool result)
export function revealRange(range: Range, stop: Element): void {
  for (let element = range.startContainer.parentElement; element; element = element.parentElement) {
    const style = getComputedStyle(element);
    const scrollsY = /(auto|scroll)/.test(style.overflowY) && element.scrollHeight > element.clientHeight;
    const scrollsX = /(auto|scroll)/.test(style.overflowX) && element.scrollWidth > element.clientWidth;
    if (scrollsY || scrollsX) {
      const target = range.getBoundingClientRect();
      const box = element.getBoundingClientRect();
      if (scrollsY && (target.top < box.top || target.bottom > box.bottom)) {
        element.scrollTop += target.top - box.top - (box.height - target.height) / 2;
      }
      if (scrollsX && (target.left < box.left || target.right > box.right)) {
        element.scrollLeft += target.left - box.left - (box.width - target.width) / 2;
      }
    }
    if (element === stop) break;
  }
}
