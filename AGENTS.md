# AI エージェント向けの情報

Claude Code などの CLI エージェントを快適に使うための Tauri 製アプリ。ウィンドウは 1 つで、タブごとに次のどちらかを使う。

- チャットタブ: Claude Code を stream-json モードで起動し、JSON でやりとりするチャット画面。起動時はこのタブが 1 つ開く
- ターミナルタブ: 上部に xterm.js のターミナル、下部に ACE の入力エリアを置き、Command + Enter で入力内容をターミナルに送る

## 技術スタック

- フロントエンド: SvelteKit 5 (runes)、Tailwind CSS 4 (`@tailwindcss/vite`)、xterm.js 5.5 (WebGL / Unicode11 / web-links アドオン)、ACE Editor (Markdown モード、Monokai、VSCode キーバインド)
- バックエンド: Tauri 2、Rust、portable-pty
- パッケージマネージャは pnpm。`package-lock.json` も残っているので、`package.json` を変えたら `npm install --package-lock-only --ignore-scripts` で追従させる

## コマンド

```bash
pnpm tauri dev                  # 開発起動
pnpm tauri build                # リリースビルド (.app / .dmg)
pnpm tauri build --bundles app  # .app だけ作る
pnpm check                      # svelte-check
cd src-tauri && cargo check
```

`.j-menu.yaml` に dev / build を登録してある。

macOS 27.0 では DMG の作成が `hdiutil: create failed - Resource busy` で失敗する (`--verbose` を付けないとこのメッセージは出ない)。`hdiutil create -srcfolder` が一時ボリュームをアンマウントできないためで、このプロジェクトに固有の問題ではない。`.app` は `--bundles app` で作れる。

## 実機での確認

WebView の中のボタンは外から確実には操作できないが、ネイティブメニューは System Events から押せる。プロセス名は実行バイナリ名の `cli-agent-chat`。

```bash
osascript -e 'tell application "System Events" to tell process "cli-agent-chat"
set frontmost to true
delay 0.4
click menu item "New Chat Tab" of menu "Shell" of menu bar 1
end tell'

pgrep -f 'input-format stream-json' | wc -l                  # チャットタブの claude の数
pgrep -P "$(pgrep -f target/debug/cli-agent-chat | head -1)"  # アプリの子プロセス (シェルと claude)
```

タブを開く / 閉じる / Quit のたびにプロセス数を数えると、プロセスの取りこぼしを確認できる。スクリーンショットは `screencapture -x -o -l <ウィンドウ ID>` で撮る。ウィンドウ ID は `CGWindowListCopyWindowInfo` で引き、所有者が `cli-agent-chat`・layer 0 のうち面積が最大のものを選ぶ (同じ所有者の小さな補助ウィンドウが先に見つかることがある)。

## 構成

- `src/routes/+page.svelte`: タブバー、タブ状態 (チャット / ターミナル)、ターミナル用の ACE 入力エリア、Rust からのイベントの振り分け
- `src/lib/ChatTab.svelte`: チャットタブ 1 つぶんの画面。stream-json のイベントを正規化して表示し、自分の入力欄と claude プロセスを持つ
- `src/lib/terminal-session.ts`: ターミナルタブ 1 つぶんの xterm (アダプティブレンダリング、リサイズ、スクロールポーリング、リンク、入力キュー)
- `src/lib/show-window.ts`: 初回描画後にウィンドウを表示する処理
- `src-tauri/src/lib.rs`: PTY セッション管理、ネイティブメニュー、設定ファイル読み込み
- `src-tauri/src/claude_json.rs`: チャットタブの `claude` 子プロセスの起動・中継・終了
- 設定ファイル: `~/.config/cli-agent-chat/config.yaml` (`startupCommand`、`workingDirectory`)

## 設計上の要点

### タブ

- タブの一覧はフロントだけが持つ (`tabs: { id, title, kind }[]`)。タブ ID はチャットとターミナルで共通の連番
- 最後のタブを閉じても (最後のシェルが終了しても) アプリは終了せず、タブが 1 つも無い画面になる。終了は Cmd+Q だけ
- 非アクティブタブは `visibility: hidden`。`display: none` だとサイズ 0 で、ターミナルの cols / rows が最小値まで縮む
- ターミナルと入力エリアは常に同じ大きさで置いたままにし、チャットタブと「タブが無い画面」はその上に重ねる。前面のタブの種類で入力エリアを出し入れすると、裏にあるターミナルの cols / rows が変わるため。重ねる側には z-index が要る (ACE のガターが z-index: 4 で上に出る)

### ターミナルタブと PTY の対応

- タブ ID はフロントが採番して `start_shell(id, generation)` に渡す。invoke が返る前に届く `terminal_output {id, data}` を振り分けるため
- Rust 側は `Sessions { map, generation, highest_tab_id }` を 1 つの Mutex で持つ。`reset_shells` (フロント初期化時) が残っているシェルを全て終了して世代を進め、古いページの `start_shell` は世代不一致で拒否する。タブ ID は再利用しない
- シェルが終了すると `terminal_exit {id}` を送り、フロントがタブを取り除く
- 入力はタブごとの `sync_channel` + 専用書き込みスレッド。フロント側も `TerminalSession.inputQueue` で `start_shell` → resize → 入力を直列化する (Tauri の invoke は独立タスクなので、並行に投げると到着順が保証されない)
- `createTerminalTab` は `terminal.start()` を `terminal.open()` より先に呼ぶ。open 前に届いた出力は `preOpenOutput` に溜める

### チャットタブと claude プロセスの対応

`claude -p --input-format stream-json --output-format stream-json --verbose --include-partial-messages --permission-prompt-tool stdio` を子プロセスとして起動し、stdin / stdout の JSON 行を `claude_write` / `claude_event` で中継する。JSON の組み立てと解釈はフロント (`ChatTab.svelte`) が行う。

- ツールの権限確認は `control_request` (`can_use_tool`) で届き、画面の Allow / Deny から `control_response` を返す。未対応の `control_request` にはエラーを返す (返さないと Claude Code が待ち続ける)
- プロセス ID はタブ ID とは別の連番で、ページ (`+page.svelte`) が採番して各 `ChatTab` に渡す (`claude_start` が返る前に届くイベントを振り分けるため)。Restart のたびに新しい ID を使い、古いプロセスの残りイベントは ID の不一致で捨てる。`claude_event` などは全タブに届くので、各 `ChatTab` が自分の ID のものだけを拾う
- フロントの初期化時に `claude_reset` を呼ぶ。残っているプロセスを全て終了させて世代を進め、これまでに使われた最大の ID と世代を返す。フロントはその次の ID から採番する
- フロントは世代を `claude_start(id, generation)` に添え、Rust は世代が違う要求 (再読み込み前のページが送ったもの) を拒否する。ターミナルタブの `start_shell(id, generation)` と同じ考え方
- `claude_start` は世代の検査から一覧への登録までロックを握る。起動と登録の間に全終了が走ると、一覧に無いプロセスを止められないため
- プロセスを止める経路: `claude_stop` (タブを閉じた時の `ChatTab` の `onDestroy` と、Restart)、`claude_reset` (ページ初期化)、`RunEvent::Exit` (アプリ終了)。タブを閉じた時に `claude_start` の応答待ちだった場合は、応答を受けた `ChatTab` が止める
- 終了は SIGTERM を送り、2 秒待って終わらなければ SIGKILL。SIGKILL だと claude が実行中のツールのコマンドを止められず、そのコマンドが残る。`claude_stop` / 全終了が作る終了待ちのスレッドは、アプリの終了時に全て join する
- stdout が閉じてもプロセスが終了しているとは限らないので、stdout を読むスレッドは終了を確認できるまでプロセスを一覧に残す (その間もタブを閉じる・アプリを終了する、のどちらからも止められる)。2 秒待っても終わらなければ、そのスレッドが終了させる
- `claude_exit` は、stdout を読むスレッドが自分でプロセスを一覧から取り除けた時だけ送る。`claude_stop` や全終了で止めたプロセスには送らないので、止めた側のフロントは自分で状態を更新する
- `claude` はログインシェル (`$SHELL -lc 'exec claude "$@"'`) 経由で探す。PATH を `.zshrc` でしか通していない環境では見つからない。`-lc` と `"$@"` は sh 互換のシェル (zsh / bash など) 前提で、fish や tcsh では起動できない

### ネイティブメニュー

Tauri 標準メニューの Cmd+W は「ウィンドウを閉じる」で WebView より先に処理される。メニューを自前で構築し、アクセラレータを `menu_action` イベントでフロントに渡す。タブの操作は全てフロントが行う。

| キー | `menu_action` | 動作 |
|---|---|---|
| Cmd+T | `new_chat_tab` | チャットタブを開く |
| Cmd+Shift+T | `new_terminal_tab` | ターミナルタブを開く |
| Cmd+W | `close_tab` | タブを閉じる。タブが無ければ `hide_app` でアプリを隠す |
| Cmd+Shift+] / Cmd+Shift+[ | `next_tab` / `prev_tab` | 次 / 前のタブ |

ウィンドウの閉じるボタンはアプリを隠す (`CloseRequested` を止めて `app_handle.hide()`)。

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
- ターミナルタブを開くたびに `startupCommand` が実行される
- チャットタブの Restart は、前のプロセスの終了を待たずに次を起動する (SIGTERM は送信済み)
- チャットタブは `$SHELL` が sh 互換 (zsh / bash など) でないと claude を起動できない
- チャットタブは、応答の中断と、権限確認の取り消し (`control_cancel_request`) に未対応
- ターミナルタブごとに WebGL コンテキストを使うので、16 枚程度を超えると古いタブの描画が消えることがある

## 参考プロジェクト

- secondary-terminal (`~/workspace/secondary-terminal`): VSCode 拡張のターミナル。xterm.js の設定の参考
- textpad (`~/workspace/textpad`): ACE エディタの使い方、config.yaml の読み込みの参考
