import DOMPurify from 'dompurify';
import { Marked } from 'marked';

// 属性値とテキストのどちらにも使える形にする。文字参照 (&amp; など) は二重に変換しない
function escapeHtml(text: string): string {
  return text.replace(/&(?!(#\d{1,7}|#[Xx][a-fA-F0-9]{1,6}|\w+);)/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');
}

// 端末と同じく、1 つの改行をそのまま改行として見せる (breaks)
const marked = new Marked({ gfm: true, breaks: true });

marked.use({
  renderer: {
    // 本文中の HTML タグは文字として見せる。エージェントが HTML の書き方を説明する時に、タグが消えると読めない
    html({ text }) {
      return escapeHtml(text);
    },
    // marked は <pre> / <script> / <style> の開始タグより後ろの文字を、エスケープ済みの HTML として扱い、そのまま出す
    text(token) {
      if (token.type === 'text' && token.escaped && !token.tokens) return escapeHtml(token.text);
      return false;
    },
    // 画像は読み込まず、リンクにする。表示するだけで外部のサーバーへアクセスが飛ぶのを避ける
    image({ href, text, tokens }) {
      const label = tokens ? this.parser.parseInline(tokens, this.parser.textRenderer) : text;
      return `<a href="${escapeHtml(href)}">${escapeHtml(label || href)}</a>`;
    },
  },
});

// marked が出すタグだけを通す。WebView は Tauri のコマンドを呼べるので、スクリプトを実行できる要素や属性を残さない
const SANITIZE_OPTIONS = {
  ALLOWED_TAGS: [
    'p', 'br', 'hr', 'strong', 'em', 'del', 'code', 'pre', 'blockquote',
    'ul', 'ol', 'li', 'h1', 'h2', 'h3', 'h4', 'h5', 'h6', 'a',
    'table', 'thead', 'tbody', 'tr', 'th', 'td', 'input',
  ],
  ALLOWED_ATTR: ['href', 'title', 'align', 'start', 'class', 'type', 'checked', 'disabled'],
  ALLOW_DATA_ATTR: false,
};

// リンク先を入れておく属性。href のままだと、クリック以外の経路 (右クリックのメニューなど) で WebView がそのページへ
// 移動できる。移動先のページはアプリのコマンドを呼べるので、WebView が辿れる形では残さない
export const LINK_ATTRIBUTE = 'data-href';

DOMPurify.addHook('afterSanitizeAttributes', (node) => {
  if (node.tagName !== 'A') return;
  const href = node.getAttribute('href');
  if (href === null) return;
  node.removeAttribute('href');
  node.setAttribute(LINK_ATTRIBUTE, href);
  // 開く前に行き先を確かめられるようにする
  if (!node.hasAttribute('title')) node.setAttribute('title', href);
});

// エージェントや利用者の Markdown を、画面に差し込める HTML にする
export function renderMarkdown(text: string): string {
  const html = marked.parse(text, { async: false });
  return DOMPurify.sanitize(html, SANITIZE_OPTIONS);
}

// 外部のアプリで開いてよいリンクか。相対パスなどをそのまま開くと、WebView がアプリの画面から移動してしまう
export function isExternalLink(href: string): boolean {
  return /^(https?:|mailto:)/i.test(href);
}
