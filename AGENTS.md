# AI エージェント向けの情報

Claude Code などの CLI エージェントを快適に使うための Tauri 製ターミナルアプリ。上部に xterm.js のターミナル、下部に ACE の入力エリアを置き、Command + Enter で入力内容をターミナルに送る。

## 技術スタック

- フロントエンド: SvelteKit 5 (runes)、Tailwind CSS 4 (`@tailwindcss/vite`)、xterm.js 5.5 (WebGL / Unicode11 / web-links アドオン)、ACE Editor (Markdown モード、Monokai、VSCode キーバインド)
- バックエンド: Tauri 2、Rust、portable-pty
- パッケージマネージャは pnpm。`package-lock.json` も残っているので、`package.json` を変えたら `npm install --package-lock-only --ignore-scripts` で追従させる

## コマンド

```bash
pnpm tauri dev      # 開発起動
pnpm tauri build    # リリースビルド (.app / .dmg)
pnpm check          # svelte-check
cd src-tauri && cargo check
```

`.j-menu.yaml` に dev / build を登録してある。

## 構成

- `src/routes/+page.svelte`: タブバー、タブ状態、ACE 入力エリア、Rust からのイベントの振り分け
- `src/lib/terminal-session.ts`: タブ 1 つぶんの xterm (アダプティブレンダリング、リサイズ、スクロールポーリング、リンク、入力キュー)
- `src/routes/json/+page.svelte`: Claude Client (GUI)。stream-json のイベントを正規化して表示するチャット画面
- `src/lib/show-window.ts`: 初回描画後にウィンドウを表示する処理 (両ウィンドウで共有)
- `src-tauri/src/lib.rs`: PTY セッション管理、ネイティブメニュー、設定ファイル読み込み
- `src-tauri/src/claude_json.rs`: Claude Client (GUI) のウィンドウと、`claude` 子プロセスの起動・中継・終了
- 設定ファイル: `~/.config/cli-agent-chat/config.yaml` (`startupCommand`、`workingDirectory`)

## 設計上の要点

### タブと PTY の対応

- タブ ID はフロントが採番して `start_shell(id, generation)` に渡す。invoke が返る前に届く `terminal_output {id, data}` を振り分けるため
- Rust 側は `Sessions { map, generation, starting, highest_tab_id }` を 1 つの Mutex で持つ。`reset_shells` (フロント初期化時) が残っているシェルを全て終了して世代を進め、古いページの `start_shell` は世代不一致で拒否する。タブ ID は再利用しない
- 「最後のシェルが無くなったらアプリ終了」の判定は `remove_session` に一元化し、起動中 (`starting`) のシェルも数える。自然終了・`close_shell`・起動予約の解放のどの経路でも取りこぼさない
- 入力はタブごとの `sync_channel` + 専用書き込みスレッド。フロント側も `TerminalSession.inputQueue` で `start_shell` → resize → 入力を直列化する (Tauri の invoke は独立タスクなので、並行に投げると到着順が保証されない)
- `createTab` は `terminal.start()` を `terminal.open()` より先に呼ぶ。open 前に届いた出力は `preOpenOutput` に溜める
- 非アクティブタブは `visibility: hidden`。`display: none` だとサイズ 0 で cols / rows が最小値まで縮む

### ネイティブメニュー

Tauri 標準メニューの Cmd+W は「ウィンドウを閉じる」で WebView より先に処理される。メニューを自前で構築し、Cmd+T / Cmd+W / Cmd+Shift+] / Cmd+Shift+[ をアクセラレータとして `menu_action` イベントでフロントに渡す。タブが 1 つの時の Cmd+W はアプリを隠す。

メインウィンドウ以外 (Claude Client) がフォーカス中の時は、Cmd+W はそのウィンドウを閉じ、タブ操作 (Cmd+T / Cmd+Shift+] / Cmd+Shift+[) は無視する。

### Claude Client (GUI)

Shell > Claude Client (GUI) (Cmd+J) で別ウィンドウ (ラベル `json`、ルート `/json`) を開く。ターミナルを介さず、`claude -p --input-format stream-json --output-format stream-json --verbose --include-partial-messages --permission-prompt-tool stdio` を子プロセスとして起動し、stdin / stdout の JSON 行を `claude_write` / `claude_event` で中継する。JSON の組み立てと解釈はフロントが行う。

- ツールの権限確認は `control_request` (`can_use_tool`) で届き、画面の Allow / Deny から `control_response` を返す。未対応の `control_request` にはエラーを返す (返さないと Claude Code が待ち続ける)
- プロセス ID はフロントが採番する (`claude_start` が返る前に届くイベントを振り分けるため)。フロントの初期化時に `claude_reset` を呼び、残っているプロセスを全て終了させ、これまでに使われた最大の ID の次から採番する。ID は再利用しない
- プロセスを止める経路は Rust 側に持つ: `claude_stop` (再起動)、`claude_reset` (ページ初期化)、ウィンドウの `Destroyed`、`RunEvent::Exit`。ウィンドウを閉じると WebView ごと破棄されるので、フロントの `onDestroy` には頼らない
- `Processes.generation` は全終了のたびに進む。フロントは `claude_reset` で受け取った世代を `claude_start(id, generation)` に添え、Rust は世代が違う要求 (閉じたウィンドウや再読み込み前のページが送ったもの) を拒否する。タブの `start_shell(id, generation)` と同じ考え方
- `claude_start` は世代の検査から一覧への登録までロックを握る。起動と登録の間に全終了が走ると、一覧に無いプロセスを止められないため
- 終了は SIGTERM を送り、2 秒待って終わらなければ SIGKILL。SIGKILL だと claude が実行中のツールのコマンドを止められず、そのコマンドが残る。終了待ちは別スレッドで行い、アプリの終了時にはそのスレッドを全て join する
- `claude_exit` は、stdout を読むスレッドが自分でプロセスを一覧から取り除けた時だけ送る。`claude_stop` や全終了で止めたプロセスには送らないので、止めた側のフロントは自分で状態を更新する
- `claude` はログインシェル (`$SHELL -lc 'exec claude "$@"'`) 経由で探す。PATH を `.zshrc` でしか通していない環境では見つからない

### 起動時の白フラッシュ

macOS の WKWebView は初回描画まで白く、wry は `backgroundColor` を WebView に適用する処理が iOS 専用。ウィンドウは `visible: false` で作り、フロントが初回描画後 (2 フレーム後) に `show()` する。Rust 側に 3 秒後のフォールバックあり。`app.html` の背景色はインライン style (CSS 読み込み前から暗くする)。

### フォント

- RobotoMono Nerd Font Mono を `static/fonts/` に置き、`app.css` の `@font-face` で明示的に読み込む。WKWebView はシステムフォントを自動では拾わない
- Terminal の `lineHeight` (1.2) と `fontFamily` は CSS 側と揃える

### リンク

`@xterm/addon-web-links` と `linkHandler` (OSC 8) の両方で、Cmd / Ctrl 押下時だけ `@tauri-apps/plugin-opener` の `openUrl` で開く。

## 既知の制限

- タブを閉じる時に確認ダイアログは出ない
- SIGHUP を無視して端末を握るプロセス (nohup 等) は残り、その場合 PTY の読み書きスレッドが残る
- 新規タブでも `startupCommand` が実行される
- 最後のタブのシェルが終了すると、Claude Client を使用中でもアプリが終了する
- Claude Client の Restart は、前のプロセスの終了を待たずに次を起動する (SIGTERM は送信済み)
- Claude Client は 1 ウィンドウ 1 セッション。応答の中断と、権限確認の取り消し (`control_cancel_request`) には未対応
- タブごとに WebGL コンテキストを使うので、16 枚程度を超えると古いタブの描画が消えることがある

## 参考プロジェクト

- secondary-terminal (`~/workspace/secondary-terminal`): VSCode 拡張のターミナル。xterm.js の設定の参考
- textpad (`~/workspace/textpad`): ACE エディタの使い方、config.yaml の読み込みの参考
