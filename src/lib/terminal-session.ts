import type { Agent } from '$lib/tab-spec';
import { invoke } from '@tauri-apps/api/core';
import { openUrl } from '@tauri-apps/plugin-opener';
import type { Terminal } from '@xterm/xterm';
import type { SearchAddon } from '@xterm/addon-search';
import { TERMINAL_FIND_HIGHLIGHT_LIMIT, TERMINAL_FIND_OPTIONS } from '$lib/terminal-find';

export const TERMINAL_BG_COLOR = '#231003';
const TERMINAL_FG_COLOR = '#d4d4d4';
const FONT_FAMILY =
  '"RobotoMono Nerd Font Mono", "RobotoMono Nerd Font", "Roboto Mono", Consolas, "Courier New", monospace';

type XtermModules = {
  Terminal: typeof import('@xterm/xterm').Terminal;
  WebglAddon: typeof import('@xterm/addon-webgl').WebglAddon;
  Unicode11Addon: typeof import('@xterm/addon-unicode11').Unicode11Addon;
  WebLinksAddon: typeof import('@xterm/addon-web-links').WebLinksAddon;
  SearchAddon: typeof import('@xterm/addon-search').SearchAddon;
};

let xtermModulesPromise: Promise<XtermModules> | null = null;

async function loadXtermModules(): Promise<XtermModules> {
  xtermModulesPromise ??= (async () => {
    const [{ Terminal }, { WebglAddon }, { Unicode11Addon }, { WebLinksAddon }, { SearchAddon }] = await Promise.all([
      import('@xterm/xterm'),
      import('@xterm/addon-webgl'),
      import('@xterm/addon-unicode11'),
      import('@xterm/addon-web-links'),
      import('@xterm/addon-search'),
    ]);

    // フォントを明示的にロード
    await document.fonts.ready;
    await document.fonts.load('14px "RobotoMono Nerd Font Mono"');

    return { Terminal, WebglAddon, Unicode11Addon, WebLinksAddon, SearchAddon };
  })();
  return xtermModulesPromise;
}

// 誤クリックで開かないよう、Cmd (Windows/Linux は Ctrl) を押している時だけ開く
function openLinkWithModifier(event: MouseEvent, uri: string) {
  if (!(event.metaKey || event.ctrlKey)) return;
  openUrl(uri).catch((e) => console.error('Failed to open link:', e));
}

export type FindResults = { resultIndex: number; resultCount: number };

export type TerminalSessionOptions = {
  onTitleChange: (title: string) => void;
  // 出力を画面に反映した時 (タブ名と要約の生成を予約するのに使う。tab-summary.ts)
  onOutput?: () => void;
};

// タブ 1 つぶんのターミナル (xterm.js + Rust 側の PTY)
export class TerminalSession {
  readonly id: number;
  readonly element: HTMLDivElement;
  private terminal: Terminal | null = null;
  private search: SearchAddon | null = null;
  // 検索の件数が変わった時に呼ぶ (出力が増えると addon が自分で数え直して知らせてくる)
  onFindResults: ((results: FindResults) => void) | null = null;
  // 検索中か。検索中は最上部からの自動スクロールを止める (先頭近くの一致へ移ると viewportY が 0 になり、
  // 止めないと 1 秒以内に最下部へ戻されて一致が見えなくなる)
  private finding = false;
  private resizeObserver: ResizeObserver | null = null;
  private scrollPollingInterval: ReturnType<typeof setInterval> | null = null;
  // ちらつき対策: 書き込みバッファリング用変数
  private writeBufferData = '';
  // xterm を open する前に届いた出力 (start_shell は open より先に投げるため)
  private preOpenOutput = '';
  private writeBufferPending = false;
  private writeBufferTimer: ReturnType<typeof setTimeout> | null = null;
  // アダプティブレンダリング: 更新頻度に基づいて遅延を調整
  private lastWriteTime = 0;
  private recentWriteCount = 0;
  private adaptiveDelayMs = 16;
  private lastResizeTime = 0;
  // start_shell と terminal_input を 1 本の Promise チェーンで直列化する。
  // Tauri は invoke ごとに独立したタスクを立てるので、並行に投げると到着順が保証されない
  private inputQueue: Promise<unknown> = Promise.resolve();
  private pendingInputs = 0;
  private disposed = false;
  // Rust 側のキュー上限 (256) とは別に、invoke 完了待ちのクロージャが溜まり続けないようにする
  private static readonly MAX_PENDING_INPUTS = 512;

  constructor(id: number, host: HTMLElement) {
    this.id = id;
    this.element = document.createElement('div');
    this.element.className = 'absolute inset-0 overflow-hidden ps-2';
    this.element.style.backgroundColor = TERMINAL_BG_COLOR;
    // display: none だとサイズ 0 で cols/rows が計算されて最小値まで縮むので、visibility で隠す
    this.element.style.visibility = 'hidden';
    host.appendChild(this.element);
  }

  async open(options: TerminalSessionOptions) {
    const { Terminal, WebglAddon, Unicode11Addon, WebLinksAddon, SearchAddon } = await loadXtermModules();
    // モジュール読み込み中にタブが閉じられた場合、外された要素に xterm を作らない
    if (this.disposed) return;

    const terminal = new Terminal({
      cursorBlink: true,
      fontSize: 14,
      letterSpacing: 0,
      lineHeight: 1.2,
      fontFamily: FONT_FAMILY,
      theme: {
        background: TERMINAL_BG_COLOR,
        foreground: TERMINAL_FG_COLOR,
      },
      allowProposedApi: true,
      // OSC 8 ハイパーリンク用。未指定だと xterm は confirm() で確認ダイアログを出す
      linkHandler: {
        activate: openLinkWithModifier,
      },
    });
    this.terminal = terminal;

    // Unicode11 アドオンを読み込み
    terminal.loadAddon(new Unicode11Addon());
    terminal.unicode.activeVersion = '11';

    terminal.loadAddon(new WebLinksAddon(openLinkWithModifier));

    // Cmd+F の検索。addon は各行の文字をキャッシュし、改行・カーソル移動・リサイズの時だけ捨てる。
    // 全画面のアプリが同じ位置にカーソルを戻して描き直すと古い文字で探すことになるので、書き込みのたびに捨てる。
    // addon も onWriteParsed で一致を数え直すので、それより先に捨てるよう loadAddon の前に購読する。
    // 非公開のメソッドなので、無ければ何もしない (cyberneura/astragal の search.ts と同じ対処)
    const search = new SearchAddon({ highlightLimit: TERMINAL_FIND_HIGHLIGHT_LIMIT });
    terminal.onWriteParsed(() => (search as unknown as { _destroyLinesCache?: () => void })._destroyLinesCache?.());
    terminal.loadAddon(search);
    search.onDidChangeResults((results) => this.onFindResults?.(results));
    this.search = search;
    if (options.onOutput) terminal.onWriteParsed(options.onOutput);

    // WebGL アドオンを読み込み (高速レンダリング)
    try {
      terminal.loadAddon(new WebglAddon());
    } catch (e) {
      console.warn('WebGL addon could not be loaded:', e);
    }

    terminal.open(this.element);

    if (this.preOpenOutput) {
      const buffered = this.preOpenOutput;
      this.preOpenOutput = '';
      this.write(buffered);
    }

    // Shift + Enter を Alt + Enter に変換するキーハンドラー
    terminal.attachCustomKeyEventHandler((event: KeyboardEvent) => {
      if (
        event.type === 'keydown' &&
        event.key === 'Enter' &&
        event.shiftKey &&
        !event.ctrlKey &&
        !event.altKey &&
        !event.metaKey
      ) {
        event.preventDefault();
        event.stopPropagation();

        // Alt+Enter のシーケンス (ESC + CR) を送信
        this.sendInput('\x1b\r').catch((e) => console.error('Failed to send input:', e));
        return false;
      }
      return true;
    });

    terminal.onData((data: string) => {
      this.sendInput(data).catch((e) => console.error('Failed to send input:', e));
    });

    terminal.onResize((size: { cols: number; rows: number }) => {
      // 入力と同じキューに乗せて、start_shell より前に飛ばないようにする
      this.enqueue(() => invoke('terminal_resize', { id: this.id, cols: size.cols, rows: size.rows })).catch((e) =>
        console.warn('Failed to resize PTY:', e),
      );
    });

    terminal.onTitleChange(options.onTitleChange);

    // 1秒ごとに最上部にいたら最下部にスクロールする
    this.scrollPollingInterval = setInterval(() => {
      if (!this.finding && terminal.buffer.active.viewportY === 0) {
        terminal.scrollToBottom();
      }
    }, 1000);

    this.resizeObserver = new ResizeObserver(() => {
      const now = Date.now();
      if (now - this.lastResizeTime < 100) {
        return;
      }
      this.lastResizeTime = now;
      setTimeout(() => this.fitToElement(), 30);
    });
    this.resizeObserver.observe(this.element);

    // 初回のリサイズ
    setTimeout(() => this.fitToElement(), 100);
  }

  // Rust 側でシェルを起動する。以後の入力は起動完了を待ってから送られる。
  // invoke はキューの continuation に乗せず同期的に投げ、以後の入力をその後ろに並べる。
  // plain は startupCommand を実行しない素のシェル (チャットタブの横に開くターミナル)
  start(generation: number, target: string, agent: Agent, cwd?: string, plain = false): Promise<void> {
    const started = invoke('start_shell', { id: this.id, generation, target, agent, cwd, plain }).then(async () => {
      // 起動前に飛んだ terminal_resize は未登録のセッション宛てで捨てられているので、現在のサイズを送り直す。
      // ここで失敗してもシェルは動いているので、起動失敗にはしない
      if (this.terminal) {
        await invoke('terminal_resize', { id: this.id, cols: this.terminal.cols, rows: this.terminal.rows }).catch(
          (e) => console.warn('Failed to resize PTY after start:', e),
        );
      }
    });
    this.pendingInputs += 1;
    const tracked = started.finally(() => {
      this.pendingInputs -= 1;
    });
    // 以後の enqueue はこの後ろに並ぶ
    this.inputQueue = this.inputQueue.catch(() => {}).then(() => tracked);
    return tracked;
  }

  sendInput(data: string): Promise<void> {
    return this.enqueue(() => invoke('terminal_input', { id: this.id, data }));
  }

  private enqueue(task: () => Promise<void>): Promise<void> {
    if (this.pendingInputs >= TerminalSession.MAX_PENDING_INPUTS) {
      return Promise.reject(new Error('Too many pending inputs'));
    }
    this.pendingInputs += 1;
    // 前の処理が失敗していても後続は実行する (起動失敗後の入力は Rust 側が Err を返す)
    const next = this.inputQueue
      .catch(() => {})
      .then(task)
      .finally(() => {
        this.pendingInputs -= 1;
      });
    this.inputQueue = next;
    return next;
  }

  focus() {
    this.terminal?.focus();
  }

  // 次 (1) / 前 (-1) の一致を選ぶ。incremental は入力のたびの検索で、今の一致が語に合い続ける限りそこに留まる。
  // 空の語では強調と選択を消すだけで、件数は知らせてこない
  find(term: string, direction: 1 | -1, incremental: boolean) {
    const search = this.search;
    if (!search) return;
    this.finding = true;
    const options = { ...TERMINAL_FIND_OPTIONS, incremental };
    if (direction === 1) search.findNext(term, options);
    else search.findPrevious(term, options);
  }

  // 強調を消す。今の一致の選択は残す (見つけた所をそのまま Cmd+C でコピーできるように)。
  // addon は出力のたびに 200ms 後の数え直しを予約し、その時の検索語で探し直す。閉じた直後に走ると
  // 消した (空の) 語で探して選択を外すので、予約を取り消す。非公開のプロパティなので、無ければ何もしない
  clearFind() {
    this.finding = false;
    const search = this.search;
    if (!search) return;
    const internals = search as unknown as { _highlightTimeout?: ReturnType<typeof setTimeout> };
    if (internals._highlightTimeout) clearTimeout(internals._highlightTimeout);
    search.clearDecorations();
  }

  getSelection(): string {
    return this.terminal?.getSelection() ?? '';
  }

  // 通常バッファの末尾 lines 行の文字 (タブ名と要約に使う)。vim などの全画面のアプリの表示中でも、
  // その前にシェルで打った内容の方がタブの用途をよく表すので、代替バッファは読まない
  recentText(lines: number): string {
    const buffer = this.terminal?.buffer.normal;
    if (!buffer) return '';
    const out: string[] = [];
    for (let y = Math.max(0, buffer.length - lines); y < buffer.length; y++) {
      out.push(buffer.getLine(y)?.translateToString(true) ?? '');
    }
    return out.join('\n').trim();
  }

  setActive(active: boolean) {
    this.element.style.visibility = active ? 'visible' : 'hidden';
  }

  /** 区画の中の位置と大きさ (CSS の値)。要素は付け替えない (付け替えると textarea のフォーカスと変換中の文字が消える) */
  place(rect: { left: string; top: string; width: string; height: string }) {
    Object.assign(this.element.style, rect);
  }

  // Rust から受け取った出力を書き込む (アダプティブレンダリング)
  write(payload: string) {
    const terminal = this.terminal;
    if (!terminal) {
      this.preOpenOutput += payload;
      return;
    }

    // 全画面再描画を示すエスケープシーケンスを検知
    // \x1b[2J = 画面クリア, \x1b[?1049h = 代替バッファ
    // \x1b[H (カーソルホーム) は頻繁に来るので除外
    const hasScreenClear = payload.includes('\x1b[2J') || payload.includes('\x1b[?1049');

    // 更新頻度を追跡
    const now = Date.now();
    if (now - this.lastWriteTime < 50) {
      this.recentWriteCount = Math.min(this.recentWriteCount + 1, 10);
    } else {
      this.recentWriteCount = Math.max(0, this.recentWriteCount - 2);
    }
    this.lastWriteTime = now;

    // 高頻度更新または画面クリアがある場合は遅延を増やす
    if (hasScreenClear || this.recentWriteCount > 5) {
      this.adaptiveDelayMs = 50; // 50ms（20fps）
    } else if (this.recentWriteCount > 2) {
      this.adaptiveDelayMs = 33; // 33ms（30fps）
    } else {
      this.adaptiveDelayMs = 16; // 16ms（60fps）
    }

    this.writeBufferData += payload;

    if (!this.writeBufferPending) {
      this.writeBufferPending = true;
      // 書き込み前にスクロール位置をチェック (最上部にいるか)
      const isAtTop = !this.finding && terminal.buffer.active.viewportY === 0;

      this.writeBufferTimer = setTimeout(() => {
        if (this.writeBufferData) {
          terminal.write(this.writeBufferData, () => {
            // 書き込み完了後、最上部にいた場合は自動的に最下部までスクロール
            if (isAtTop) {
              terminal.scrollToBottom();
            }
          });
          this.writeBufferData = '';
        }
        this.writeBufferPending = false;
        this.writeBufferTimer = null;
      }, this.adaptiveDelayMs);
    }
  }

  private fitToElement() {
    const terminal = this.terminal;
    if (!terminal) return;

    const terminalRect = this.element.getBoundingClientRect();
    const availableWidth = terminalRect.width - 20;
    const availableHeight = terminalRect.height - 5;

    // 文字幅を正確に測定
    const measurer = document.createElement('div');
    measurer.style.position = 'absolute';
    measurer.style.visibility = 'hidden';
    measurer.style.fontFamily = FONT_FAMILY;
    measurer.style.fontSize = '14px';
    measurer.style.lineHeight = '1.2';
    measurer.style.whiteSpace = 'pre';
    measurer.textContent = 'M'.repeat(10);

    document.body.appendChild(measurer);
    const rawCharWidth = measurer.getBoundingClientRect().width / 10;
    const rawLineHeight = measurer.getBoundingClientRect().height;
    document.body.removeChild(measurer);

    // 調整係数を適用
    const widthAdjustment = 0.95;
    const heightAdjustment = 1.34;

    const cols = Math.floor(availableWidth / (rawCharWidth * widthAdjustment));
    const rows = Math.floor(availableHeight / (rawLineHeight * heightAdjustment));

    const finalCols = Math.max(cols, 20);
    const finalRows = Math.max(rows, 5);

    if (terminal.cols !== finalCols || terminal.rows !== finalRows) {
      terminal.resize(finalCols, finalRows);
    }
  }

  dispose() {
    this.disposed = true;
    if (this.scrollPollingInterval !== null) {
      clearInterval(this.scrollPollingInterval);
    }
    if (this.writeBufferTimer !== null) {
      clearTimeout(this.writeBufferTimer);
    }
    this.resizeObserver?.disconnect();
    this.terminal?.dispose();
    this.terminal = null;
    this.element.remove();
  }
}
