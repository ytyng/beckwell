// チャットの会話の中の文字列検索 (Cmd+F)。
// WKWebView にはページ内検索が無いので自前で探す。見つけた位置は Range で返し、
// 塗るのは呼び出し側 (CSS Custom Highlight API)。DOM には触らない。

// Range は webview が DOM の変更に追従させ続けるので、1 文字の検索で数十万件を作らない
export const FIND_MAX_MATCHES = 5000;

export type FindResult = {
  ranges: Range[];
  // FIND_MAX_MATCHES で打ち切った
  truncated: boolean;
};

// CSS Custom Highlight API に登録する名前 (app.css の ::highlight() と合わせる)
const FIND_HIGHLIGHT = 'chat-find';
const FIND_CURRENT_HIGHLIGHT = 'chat-find-current';

// 登録はページ全体で 1 つなので、最後に塗ったもの (タブ) を覚えておく。
// 閉じたタブが持ち主のまま残ると、外された会話の DOM を Range が握り続けるため
let highlightOwner: unknown = null;

function highlightRegistry(): HighlightRegistry | null {
  return typeof CSS !== 'undefined' && 'highlights' in CSS && typeof Highlight !== 'undefined' ? CSS.highlights : null;
}

// 一致を塗る。API が無い webview では何もしない (件数と移動は呼び出し側で動く)
export function paintHighlights(owner: unknown, ranges: Range[], current: Range | undefined): void {
  const registry = highlightRegistry();
  if (!registry) return;
  highlightOwner = owner;
  registry.set(FIND_HIGHLIGHT, new Highlight(...ranges));
  if (current) registry.set(FIND_CURRENT_HIGHLIGHT, new Highlight(current));
  else registry.delete(FIND_CURRENT_HIGHLIGHT);
}

// owner が塗ったものが残っていれば消す (他のタブが塗り直した後なら触らない)
export function clearHighlights(owner: unknown): void {
  const registry = highlightRegistry();
  if (!registry || highlightOwner !== owner) return;
  highlightOwner = null;
  registry.delete(FIND_HIGHLIGHT);
  registry.delete(FIND_CURRENT_HIGHLIGHT);
}

// 正規表現の特殊文字をエスケープする
function escapeRegExp(text: string): string {
  return text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
}

// 文字の流れを切らない要素。これ以外の要素 (段落・リスト・<br> など) の境目では、一致をつなげない
const INLINE_TAGS = new Set([
  'A', 'ABBR', 'B', 'BDI', 'BDO', 'CITE', 'CODE', 'DEL', 'DFN', 'EM', 'I', 'INS', 'KBD',
  'MARK', 'Q', 'S', 'SAMP', 'SMALL', 'SPAN', 'STRONG', 'SUB', 'SUP', 'TIME', 'U', 'VAR',
]);

// node を含む、最も近いブロックの要素
function blockOf(node: Node, unit: Element): Element {
  let element = node.parentElement;
  while (element && element !== unit && INLINE_TAGS.has(element.tagName)) element = element.parentElement;
  return element ?? unit;
}

// 画面に出ていない文字か。閉じた <details> の中身 (summary 以外) と、読み上げ用でない飾り (aria-hidden) は探さない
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

// root の子要素 (会話の項目) ごとに、見えている文字をつなげて query を探す。
// data-find-ignore を付けた要素 (過去のセッションの一覧、作業中の表示、応答の相対時刻) は会話ではないので探さない。
// 項目・段落・<br> をまたぐ一致は作らない (境目に改行を挟む。検索欄は 1 行なので、改行を含む一致は無い)。
// 大文字と小文字は区別しない
export function findMatches(root: Element, query: string): FindResult {
  const ranges: Range[] = [];
  if (!query) return { ranges, truncated: false };
  // 小文字にしたコピー同士で比べると、İ のように長さが変わる文字でオフセットがずれるので、正規表現で探す
  const pattern = new RegExp(escapeRegExp(query), 'giu');
  const document = root.ownerDocument;

  for (const unit of Array.from(root.children)) {
    if (unit.hasAttribute('data-find-ignore')) continue;
    const nodes: Text[] = [];
    // nodes[i] の文字が、つなげた文字列のどこから始まるか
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

    // 一致の開始・終了のオフセットを、テキストノードとその中の位置に戻す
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

// range が見える位置まで、stop までの祖先のスクロールを送る (ツールの結果の <pre> のような、内側のスクロールも)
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
