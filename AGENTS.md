# AI エージェント向けの情報

Claude Code などの CLI エージェントを快適に使うための Tauri 製アプリ。ウィンドウは 1 つで、タブごとに次のどちらかを使う。

- チャットタブ: エージェント (Claude Code の stream-json、または Codex の app-server) を起動し、JSON でやりとりするチャット画面。起動時は、設定が無ければローカルの Claude のチャットタブが 1 つ開く
- ターミナルタブ: 上部に xterm.js のターミナル、下部に ACE の入力エリアを置き、Command + Enter で入力内容をターミナルに送る

どちらのタブも、ローカルのほかに SSH のサーバーや Kubernetes の deployment を接続先にできる。新規タブ (Cmd+T) の画面で、接続先・画面 (Chat / Terminal)・起動するもの (Claude / Codex / OpenCode / Shell) を選ぶ。

## 技術スタック

- フロントエンド: SvelteKit 5 (runes)、Tailwind CSS 4 (`@tailwindcss/vite`)、xterm.js 5.5 (WebGL / Unicode11 / web-links / search アドオン)、ACE Editor (Markdown モード、Monokai、VSCode キーバインド)、marked + DOMPurify (チャットタブの Markdown 表示)
- バックエンド: Tauri 2、Rust、portable-pty
- パッケージマネージャは pnpm。`package-lock.json` も残っているので、`package.json` を変えたら `npm install --package-lock-only --ignore-scripts` で追従させる

## コマンド

```bash
git submodule update --init     # チャットのエンジン (vendor/beckwell-ai-chat)。clone の後に 1 回
pnpm tauri dev                  # 開発起動
pnpm tauri build                # リリースビルド (.app / .dmg)
pnpm tauri build --bundles app  # .app だけ作る
pnpm tauri build --bundles nsis # Windows のインストーラー (Windows で実行する)
pnpm check                      # svelte-check
pnpm test                       # vitest (フロントのユニットテスト)
cd src-tauri && cargo check
cd src-tauri && cargo test      # 接続先のコマンド組み立てのテスト
pnpm notices                    # regenerate THIRD-PARTY-NOTICES.txt (--check only compares)
```

Claude Code の sandbox の中で `cargo test` を走らせると、`persistent_session` のテスト (`ps` を使う) と `op_bridge` のテスト (Unix ソケットを作る) が `PermissionDenied` で落ちる。sandbox の外か CI で確かめる。

リリースは `.github/workflows/release.yml`。`src-tauri/tauri.conf.json` の version が未公開の時だけ、`plan` → `test` (macOS と Windows で svelte-check / vitest / cargo test) → `draft` → `build` (macOS は universal dmg。tauri CLI が .app に Developer ID 署名 + 公証をし、dmg は `notarytool` で別に公証して staple する。Windows は署名なしの NSIS インストーラー。成果物はどちらも draft に ID で上げる) → `publish` の順に走る。PR では `test` だけが走る。構成は cyberneura/astragal の release.yml と同じ (Windows の成果物は tauri-action ではなく、dmg と同じ `gh api` で上げる)。署名と公証の Secret (`APPLE_CERTIFICATE` / `APPLE_CERTIFICATE_PASSWORD` / `APPLE_SIGNING_IDENTITY` / `APPLE_ID` / `APPLE_PASSWORD` / `APPLE_TEAM_ID`) が欠けていると `plan` で落とす (draft を作る前に止め、公証されていない dmg が公開されるのを防ぐ)。version を上げる時は `package.json` / `src-tauri/Cargo.toml` (と `Cargo.lock`・`package-lock.json`) もそろえる。ずれていると `scripts/check-versions.mjs` が `test` (PR でも走る) と `plan` で落とす。

`.j-menu.yaml` に dev / build (`.app` だけ、`.app` + `.dmg`) / local deploy を登録してある。

`pnpm local-deploy` (`scripts/local-deploy.sh`) は `.app` をビルドし、Developer ID 署名・Apple 公証・staple の検証後に `/Applications` に移動する。公証には Keychain の `cyberneura-notary` (`NOTARY_PROFILE` で変更可) を使い、失敗時は既存アプリを置き換えない。プロジェクト内の `.app` は定期バッチで消されるため、常用するビルドはこれで置く。証明書は `SIGN_IDENTITY`、移動先は `DEST_DIR` で変えられる。 `.app` の場所が変わるので、Install beckwell CLI はやり直す。

macOS 27.0 では DMG の作成が `hdiutil: create failed - Resource busy` で失敗する (`--verbose` を付けないとこのメッセージは出ない)。`hdiutil create -srcfolder` が一時ボリュームをアンマウントできないためで、このプロジェクトに固有の問題ではない。`.app` は `--bundles app` で作れる。

## 実機での確認

`BECKWELL_CONFIG=<パス> pnpm tauri dev` で、普段の設定を書き換えずに別の `config.yaml` を試せる。タブの状態 (`tabs.json`) も設定ファイルと同じディレクトリに書くので、識別子を変えて並べて起動する時も `BECKWELL_CONFIG` を付ける (付けないと利用者の `tabs.json` を上書きする)。起動する前に `pgrep -f beckwell` とポート 1420 を見て、ユーザーが既に起動していないことを確かめる (シングルインスタンスなので、起動済みならそのインスタンスを操作してしまう)。シングルインスタンスは identifier ごとなので、`pnpm tauri dev --config '{"identifier":"com.ytyng.beckwell.<名前>"}'` にすれば、利用者のアプリと並べて別のインスタンスとして起動できる (ポート 1420 は空いている必要がある)。

エージェントの実行環境に macOS のアクセシビリティ / 画面収録の権限が無いと、下の osascript と screencapture は失敗する (`osascript is not allowed assistive access`、`could not create image from window`)。その時、リモートの経路は、Rust の `pipe_command` が組み立てる argv をテストから取り出し、手元のスクリプトで stdin / stdout を繋いで確かめる。

WebView の中のボタンは外から確実には操作できないが、ネイティブメニューは System Events から押せる。プロセス名は実行バイナリ名の `beckwell` (`.app` から起動した時は CFBundleName の `Beckwell`)。

```bash
osascript -e 'tell application "System Events" to tell process "beckwell"
set frontmost to true
delay 0.4
click menu item "New Chat Tab" of menu "Shell" of menu bar 1
end tell'

pgrep -f 'input-format stream-json' | wc -l                  # チャットタブの claude の数
pgrep -f 'codex app-server' | wc -l                          # チャットタブの codex の数
pgrep -P "$(pgrep -f target/debug/beckwell | head -1)"  # アプリの子プロセス (シェルと claude)
```

タブを開く / 閉じる / Quit のたびにプロセス数を数えると、プロセスの取りこぼしを確認できる。WebView へのキー入力は `key code` で送れる (123 ←、124 →、125 ↓、126 ↑、36 return。`keystroke "文字列"` で入力欄に文字を打てる)。新規タブの画面は矢印キーと Enter だけで操作できる。

利用者の `Beckwell.app` が動いている時、System Events はプロセス名を大文字小文字を区別せずに照合するので、`process "beckwell"` は利用者のアプリと取り違える。`first process whose unix id is <PID>` で指しても、`window 1` などを変数に入れると名前の参照に戻って失敗する。画面は `screencapture -l <ウィンドウ ID>` で撮る。

キー入力は前面のアプリに届くので、利用者が別のアプリを使っていると外れる。前面に出すと、利用者が打っている文字がこちらのウィンドウに入るので、利用者が作業中の時は前面に出さず、触って確かめてもらう。WebView の中のボタンは、`entire contents of window 1` から `class of e is button and name of e is "Submit"` のように名前で探して `click e` すれば、前面に出さずに押せる。System Events の `click at {x, y}` は画面の位置を押すので、そこに利用者のウィンドウが重なっていればそちらを押す。使う時は、アプリを前面に出して前面のアプリの PID が自分のものかを確かめてから押し、すぐに戻す。ウィンドウの位置は `CGWindowListCopyWindowInfo` の bounds から取る (System Events の `position of window 1` は `first process whose unix id is` で指すと取れず、空の値で座標を計算すると別のウィンドウを押す)。座標は「ウィンドウの位置 + スクリーンショットの座標 / 倍率」。

アプリは起動しただけで前面に出る (`open -g` で起動しても、フロントの `show()` で前面になる)。利用者が作業中に起動する時は、直後に `osascript -e 'tell application "System Events" to set frontmost of (first process whose unix id is <利用者のアプリの PID>) to true'` で戻す。前面のアプリの PID は、起動する前に `lsappinfo info -only pid "$(lsappinfo front)" | grep -oE '^ *"?pid"? *= *[0-9]+' | grep -oE '[0-9]+' | head -1` で控える (macOS 27.0 では、ほかの項目を `[ NULL ]` にした複数行の中に `pid = 123` と出る。行頭の `pid` の項目だけを拾うのは、項目が埋まった出力にはバージョンやパスなど PID 以外の数字があるため。取れた値を表示して確かめてから使う)。起動済みのインスタンスへコマンドラインで要求を渡した時 (`open -n ... --args`、symlink 経由の `beckwell`。引数なしの `beckwell` も) も前面に出るので、同じように戻す。

キーもクリックも使わずに確かめるには、別の識別子の debug `.app` を作り (`pnpm tauri build --debug --bundles app --config '{"identifier":"com.ytyng.beckwell.<名前>"}'`。dev サーバーもポート 1420 も要らない)、`open -g --env BECKWELL_CONFIG=<パス> <.app>` で起動する。開くタブは、`BECKWELL_CONFIG` の隣の `tabs.json` を手で書いて決める (「タブの復元」の節。実在するセッションの ID は `claude -p ... --output-format json` の `session_id` で作れる)。起動済みのそのインスタンスには `open -g -n <.app> --args -t --mode terminal` でタブを足せる。終了は `osascript -e 'tell application id "com.ytyng.beckwell.<名前>" to quit'`。結果は、子プロセス (`pgrep -lP <PID>`。claude の引数に `--resume <ID>` があるか)、アプリが書き直した `tabs.json`、ウィンドウ ID でのスクリーンショットで見る。

スクリーンショットは `screencapture -x -o -l <ウィンドウ ID>` で撮る。撮る前に一度アプリを前面に出す (`set frontmost to true`)。一度も前面に出ていないウィンドウは WebView が描画されておらず、灰色の画面が撮れる。ウィンドウ ID は `CGWindowListCopyWindowInfo` で引き、所有者が `beckwell`・layer 0 のうち面積が最大のものを選ぶ (同じ所有者の小さな補助ウィンドウが先に見つかることがある)。

## 構成

### アプリアイコンの原画

図柄は蝶ネクタイを付けた B。原画は `resources/app-icons/icon.svg` (余白なし) と、目と蝶ネクタイを大きくした小サイズ用の `small-glyph.svg` (背景なし)。
PNG への書き出しと、`src-tauri/icons/` の PNG・`static/favicon.png` の作り直しは `resources/app-icons/README.md` の手順で行う。

### Windows アプリアイコン

`src-tauri/icons/icon.ico` は透明な余白を付けない (Windows は余白を足さないので、余白があるとタスクバーで小さく見える)。
`resources/app-icons/windows-source.png` (`icon.svg` を余白なしで 1024px に書き出したもの) から作る。

```bash
pnpm tauri icon "$PWD/resources/app-icons/windows-source.png" -o /tmp/beckwell-icons-windows
cp /tmp/beckwell-icons-windows/icon.ico src-tauri/icons/
```

`-o` を付けずに実行しない。`src-tauri/icons/` の macOS 用の画像が上書きされる。

### macOS アプリアイコン

`src-tauri/icons/Assets.car` にサイズ別画像を登録し、`src-tauri/Info.plist` の
`CFBundleIconName: Beckwell` で参照する。Tauri のリソースマッピングで `Assets.car` を
`Contents/Resources` の直下へ配置する。ICNS だけの登録では macOS 27 の小さい一覧で
白っぽい枠が付き、余白や透過の調整だけでは消えない。アセットカタログ登録で解消する。
`swift scripts/macos-icon.swift --catalog` で ICNS と小サイズ原画像から Assets.car を再生成できる。
`--repair` は ICNS と Assets.car の両方を更新する。検証は ICNS のデコードに加え、
一時アプリを NSWorkspace で描画し、小サイズの全面表示と大サイズの ICNS / カタログの描画一致を確かめる。

`src-tauri/icons/icon.icns` の 16px / 32px は `ic04` / `ic05` の ARGB にする。
`icp4` / `icp5` の PNG は ImageIO では正常でも、システム設定などの IconServices で色化けする。
修復は `swift scripts/macos-icon.swift --repair`、描画検証は `swift scripts/macos-icon.swift`。
検証は macOS の CI でも実行する。原画像と詳細は `resources/app-icons/` にある。
16px は省略しても縮小表示されるが、小さい一覧で図柄を大きくするため、通常解像度の
`ic04` / `ic05` は背景を広げた専用画像を使う。図柄 (`small-glyph.png`) は長辺を 80% にして中央に置き、長辺側の両端に約 10% の
余白を背景色で確保する (外側の透明な余白は増やさない)。同じ 32px でも Retina 用の `ic11` は
別の画像。Retina 用と 128px 以上は背景の外側の透明な余白を四辺約 10% にする。
`--generate` は固定した `resources/app-icons/` の `mac-source.png`・`small-glyph.png`・`small-background-*.png` から
全サイズを再生成する。既存の ICNS や小サイズ生成画像には依存しない。
1Password 向けに先頭は 1024px のままにする。外部の `build_icns.py` や `tauri icon` で
作り直した場合も、この描画検証を通す (PNG の寸法・有無の確認だけでは不十分)。

### ファイル

- `src/routes/+page.svelte`: タブバー、タブ状態 (チャット / ターミナル)、ターミナル用の ACE 入力エリア、Rust からのイベントの振り分け
- `src/lib/NewTab.svelte`: 新規タブの画面。接続先・画面・起動するものを選ぶ (矢印キーと Enter で操作できる)
- `src/lib/tab-spec.ts`: 新規タブで選ぶ内容 (`TabSpec`) の型、選べる組み合わせ、前回の選択の保存
- `src/lib/ChatTab.svelte`: チャットタブ 1 つぶんの画面。自分の入力欄とエージェントのプロセスを持つ。通信の解釈は `src/lib/chat/` に任せる
- `vendor/beckwell-ai-chat/` (git submodule、`cyberneura/beckwell-ai-chat`、import は `$ai-chat/<名前>.ts`): チャットのエンジン。Claude Code の stream-json (`claude.ts`)、Codex の app-server (`codex.ts`)、画面の項目と口の型 (`types.ts`)、AskUserQuestion (`questions.ts`)、過去のセッションの記録の解釈 (`claude-sessions.ts`)、Markdown の表示 (`markdown.ts`)、コピーボタン (`copy.ts`)、自動スクロールの判定 (`scroll.ts`)、時刻の表示 (`format.ts`)。fm と OpenAI / Anthropic の API のプロトコルもあるが、Beckwell では使っていない。Astragal・Kayoiji・Queryfolio と共有しているので、変える時はエンジンのリポジトリで変えて (README と AGENTS.md がある)、先にそちらを push してから submodule の版を上げる。submodule の中のローカルの `main` ブランチは origin/main と履歴がつながっていない古いものなので、上げる時は `git checkout --detach origin/main` で取る。エンジンのテストは Beckwell の `pnpm test` でも走る。相対 import に `.ts` を付けるので、tsconfig に `allowImportingTsExtensions` がある
- `src/lib/chat/`: チャットタブのアプリ側の部品。`ChatMenu.svelte` (ヘッダー右端の ⋮ メニュー: 要約バーの表示、モデルの切り替え、Restart。ヘッダーに並べていたモデルの選択欄と Restart のボタンはここへ移した)、`SessionPicker.svelte` / `session-filter.ts` (続きから始めるセッションの一覧と、その絞り込み)、`slash-commands.ts` (入力欄のスラッシュコマンドの補完)、`attachments.ts` (画像の貼り付け / ドロップの判定と入力欄に入れる印)、`QuestionCard.svelte` (AskUserQuestion の質問の表示。選んでいる途中の答えはこの中に持つ)、`index.ts` (エージェントからのプロトコルの選択)、`Markdown.svelte` (エンジンの `markdown.ts` が作る HTML の表示)、`find.ts` (会話の中の検索)、`transfer.ts` (セッションを移した後の注記と下書き)、`persistent.ts` (永続セッションの一覧の解釈)、`queue.ts` / `MessageQueue.svelte` (応答待ちの間に溜めた指示の列)、`background-tasks.ts` / `BackgroundTasks.svelte` (バックグラウンドで動いているタスクの表示)
- `src/lib/terminal-session.ts`: ターミナルタブ 1 つぶんの xterm (アダプティブレンダリング、リサイズ、スクロールポーリング、リンク、入力キュー)
- `src/lib/SideTerminal.svelte`: タブの右に開くサブターミナル。`terminal-find.ts` はその検索のキーの判定と件数の表示。`side-terminal.ts` がウィンドウの広げ方・戻し方と区画の幅を計算する。`TerminalIcon.svelte` はそのアイコン
- `src/lib/tab-drag.ts` / `src/lib/tab-order.ts`: タブバーのドラッグでの並べ替え
- `src/lib/show-window.ts`: 初回描画後にウィンドウを表示する処理
- `src-tauri/src/lib.rs`: PTY セッション管理、ネイティブメニュー、設定ファイル読み込み
- `src-tauri/src/cli.rs`: コマンドラインの引数の解釈、symlink から実行された時のクライアントの処理、CLI のインストール
- `src-tauri/src/notify.rs` / `src-tauri/src/macos/notify.m`: コマンドラインの `--notify` の OS の通知
- `src-tauri/src/agent_process.rs`: チャットタブのエージェントの子プロセスの起動・中継・終了 (JSON の中身は解釈しない)
- `src-tauri/src/claude_sessions.rs`: Claude Code の過去のセッションの記録を、接続先の側で読む (JSON の中身は解釈しない)
- `src-tauri/src/claude_transfer.rs`: Claude Code のセッションの記録を別の接続先 (または別のディレクトリ) へ写し、両側の git の状態を返す
- `src-tauri/src/claude_sandbox.rs`: Claude Code の sandbox の設定 (`sandbox.enabled`) の読み書き (ローカルの接続先だけ)
- `src-tauri/src/persistent_session.rs`: チャットタブの永続セッション。接続先で切り離して動かすエージェントの起動・中継・再生・一覧・終了の sh スクリプト
- `src-tauri/src/attachments.rs`: チャットタブに貼り付け / ドロップされた画像を tmp に置く (`save_attachment` は raw body、`import_attachment` はパスの複製。丸ごと読まずに `io::copy` で流す)
- `src-tauri/src/crash_log.rs` / `src-tauri/src/macos/exception_guard.m`: 落ちた理由の記録。Rust の panic hook と、AppKit がイベントの処理中に投げた Objective-C 例外を受け止める `-sendEvent:` の差し替え
- `src-tauri/src/target.rs`: 接続先 (ローカル / SSH / Kubernetes) の設定の検証と、接続先ごとのコマンドの組み立て
- `src/lib/tab-summary.ts` / `src-tauri/src/tab_summary.rs`: タブ名と要約の自動生成 (いつ送るか / provider の起動と応答の整形。config.yaml の `tabSummary`、既定は無効)
- `src/lib/chat/drafts.ts` / `src/lib/CloseTabConfirm.svelte`: チャットタブの書きかけの文字 (下書き) の記録と、下書きのあるタブを閉じる前の確認 (下の「下書きを失わない」)
- `src/lib/chat/session-summaries.ts` / `src-tauri/src/session_summaries.rs`: チャットタブのタブ名と要約をセッション ID ごとに覚え、続きから始めるセッションの一覧に出す (`session-summaries.json`。下の「タブ名と要約」)
- `skills/beckwell/SKILL.md`: コマンドラインの使い方を AI エージェントに教えるスキル (`npx skills add ytyng/beckwell --skill beckwell` で配る。英語。CLI のオプションを変えたら直す)
- `src/lib/tab-state.ts` / `src-tauri/src/tab_state.rs`: 終了時のタブを次の起動で開き直す (保存する形と間引き / `tabs.json` の読み書き。config.yaml の `restoreTabs`、既定は有効)
- `src-tauri/src/avatar.rs`: 接続先のアバター (`targets[].avatar`) の解釈と、手元の画像ファイルの読み込み
- `src-tauri/src/config_override.rs` / `src-tauri/src/settings.rs` / `src/lib/SettingsModal.svelte` / `src/lib/settings-form.ts`: `config_override_command` と Settings 画面 (下の「設定の GUI と config_override_command」)
- `src/lib/AboutModal.svelte` / `src/lib/built.ts` / `src-tauri/src/about.rs`: About 画面 (バージョンとローカル時刻のビルド日時。下の「ネイティブメニュー」)
- `src/lib/LicensesModal.svelte` / `src-tauri/src/notices.rs` / `scripts/generate-third-party-notices.sh` / `src-tauri/about.toml`: Third-Party Licenses (see "Third-party licenses" below)
- 設定ファイル: `~/.config/beckwell/config.yaml` (`startupCommand`、`workingDirectory`、`targets`、`startupTab`、`restoreTabs`、`tabSummary`、`config_override_command`)。環境変数 `BECKWELL_CONFIG` で別のパスを読ませられる。タブの状態 (`tabs.json`) は設定ファイルと同じディレクトリに置く

## 設計上の要点

### チャットの操作アイコン (CYBERNEURA-DEV-1487)

チャットタブの Send / Queue / Stop (停止処理中を含む) / Move… / Reconnect / End / 列の Resume / 権限確認の Allow・Deny / 質問の Submit・Decline は `ChatActionIcon.svelte` で表示する。ターミナル用に同梱している RobotoMono Nerd Font Mono の Material Design Icons を使う。ボタンの名前は `aria-label` と `title` (ホバー) に残し、テストでは `aria-label` で探す。Settings 画面、確認ダイアログ、Move… パネルの Move / Cancel、⋮ メニューの項目、状態を示すバッヂは文字で表示する。

### 入力欄のタブ (CYBERNEURA-DEV-1486)

チャットタブの入力欄の右下に、目立たない `+` (と、2 つ以上ある時はタブの番号) を出し、入力欄の中身を切り替えられるようにする。次の指示を書いている途中で、実行中のタスクへの質問に先に答えたい時のため。

- 論理は `chat/input-tabs.ts` (vitest)。ACE は 1 つのまま、前面のタブの文字だけを出し、裏のタブの文字は `ChatTab` の `inputTabs` に持つ。切り替えは `editor.setValue` で、取り消しの履歴はそのたびに捨てる (別のタブの文字に戻らないように)
- 閉じるボタンは置かない。空のタブは離れた時に閉じる (送った後のタブ、開いただけのタブ)。`+` で離れるタブは空でも閉じない。上限 9
- 添付の印を入れている間 (`pendingBatches`。アンカーが今の文字を指している)、添付を待って送ろうとしている間 (`sending`)、記録を移している間 (`moving`) は切り替えない
- 下書き (`draftText()`、閉じる前の確認・タブの復元・Move… の持ち越し) は、文字のあるタブを空行でつないだ 1 つの文字にする (裏のタブの文字を黙って失わないため)。**開き直すと 1 つのタブにまとまる** (タブの分け方は記録しない)
- ページを通した動き (切り替え・取り消し・空のタブが閉じる) は `build/` + `__TAURI_INTERNALS__` のモックで Chrome で確かめた。実機は未確認

### タブ

- タブの一覧はフロントだけが持つ (`tabs: { id, title, kind, target }[]`)。タブ ID は全ての種類で共通の連番
- `kind` は `launcher` (新規タブの画面) / `chat` / `terminal`。新規タブの画面で Open すると、そのタブがあった位置に新しい ID のタブを入れ替える
- 最後のタブを閉じても (最後のシェルが終了しても) アプリは終了せず、タブが 1 つも無い状態になる。その間は新規タブの画面 (`NewTab`) をタブバーに出さずに表示し、そこで Open したタブを末尾に足す。タブが無い時の Cmd+W はアプリを隠す。終了は Cmd+Q だけ
- タブバーの右端の新規ボタンは `+` (新規タブの画面) だけ。ターミナルタブを直接開くのはメニューと Shift+Cmd+T
- タブの番号 (1〜9) は、チャットタブのエージェントの状態を示す丸に載せる (番号の無いタブは丸だけ)。状態は `chat/waiting.ts` の `agentState` が決め、`ChatTab` が `onAgentStateChange` でページに知らせ、ページは `TabInfo.agentState` に持つ (保存しない)。見た目のクラスは `tab-bar.ts`、動く丸は `app.css`。ページとチャットタブを通した動きは、Tauri の IPC と ACE をモックして mount する `src/lib/tab-indicator.svelte.test.ts` で確かめる。ターミナルタブは対象外 (claude の状態を読めない)
  - `needs-answer` (権限確認か質問の返事待ち。`isWaitingForInput`): 赤の点滅。タブの文字も赤系になり、タイトルの右に `!` のバッヂが出る (裏のタブなら背景も変える)。`!` は、赤と緑を見分けにくい時と、動きを減らす設定で点滅しない時のため。名前の入力欄を出している間は、丸だけを出す
  - `working` (起動中と応答中): 黄色で脈打つ。起動中は、今のプロセスから最初の出力が届くまで (`ready` だけでは見ない。Claude は最初の要求を書けただけで `ready` になる)
  - `needs-prompt` (指示待ち。起動し終えたばかりのタブと、列が保留の時も): 緑で動かない
  - `stopped` (プロセスが動いていない): 丸なし。返事待ちの項目が残っていても、答えを届ける先が無いので赤にしない。ただし、回線が切れただけの永続セッション (`canReconnect`) は接続先のエージェントが返事を待っているので赤のままにする (切れている間に別のタブが答えても、繋ぎ直すまで赤のまま)
  - Claude が自分から始めたターン (バックグラウンドの作業の完了など) と、Remote Control の別の端末から始めたターンは `busy` が立たないので、その間も緑のまま
- タブはドラッグで並べ替えられる (`tab-drag.ts` の action、並びの計算は `tab-order.ts`。cyberneura/astragal の tab-drag.ts が元で、挿入先を離した位置で決め直す点と、終わった時に前面のタブの入力欄へフォーカスを移す点が違う)。HTML の drag and drop ではなく pointer イベントで行う (ファイルのドロップを Tauri の `onDragDropEvent` に届かせ続けるため)。5px 動くまではドラッグにせず、クリックとダブルクリックはタブのボタンに届く。動いたらバーに `setPointerCapture` (離した時のクリックはバーに届き、タブは前面にならない)。挿入先は離した位置で決め直す (最後の pointermove の後にタブが増減していることがある): その位置のタブの左半分なら前、右半分なら後ろ、末尾の空きなら最後のタブの後ろ、バーの外なら並べ替えない。端 24px で横スクロール。Esc で取り消し、離すまでの Esc は取り消した後も window の capture で拾って止める (チャットタブの Esc は応答を止めるため)。キャプチャは離すまで残す。× のボタンと名前の入力欄 (`data-tab-no-drag`) からは始めない。タブを押すとフォーカスが外れる (WebKit は body へ、Chromium = Windows の WebView2 は押したボタンへ)。クリックならタブが前面になって入力欄が取り返すが、ドラッグでは前面にならないので、ドラッグが終わった時にフォーカスが body かタブの中にあれば、前面のタブの入力欄へ移す (`endTabDrag` → `focusTabInput`。そのままだと打った文字が消え、Esc がチャットタブにタブの外のキーとして無視される)。クリックのフォーカスの動きは変えていない (止めると、権限確認のボタンなどにフォーカスが残り、Space / Enter がそこへ届く)。名前の編集中にドラッグが始まったら確定する (blur が起きないことがあり、編集中のタブが並べ替えで動くと WebKit は blur を出さずにフォーカスだけ失う)。印はクラスではなく `data-tab-dragging` / `data-tab-drop` で付ける (Svelte はタブの状態が変わるたびに `class` を書き直す)。並べ替えたらすぐ保存する (`saver.flush()`)。タブの中身 (チャットタブ・新規タブの画面・サブターミナル) は、タブバーの並びではなく ID の順 (`contentTabs`) で置く。並べ替えで要素が DOM の中を動くと、WebKit は入力欄のフォーカスと会話のスクロール位置を捨てる
- タブをダブルクリックすると、タブの中に名前の入力欄が出る (CYBERNEURA-DEV-1512)。Enter / Tab か、利用者が入力欄の外を押した・ウインドウを離れた時に確定、Esc で取り消し。アプリが入力欄 (ACE) へ勝手にフォーカスを移した時 (チャットタブの起動が終わった時等) は確定せず名前の入力欄に戻す。ダイアログ (閉じる確認、Settings) がフォーカスを取った時は確定してダイアログに任せる (戻すと取り合いになる)。判定は `onRenameBlur` (直前 1 秒の pointerdown、`document.hasFocus()`、移った先が `.ace_editor` か)。Cmd+W は閉じる確認を出す前に、別のタブへ移った時 (`activateTab`) は移る前に編集を確定する。名前の無いタブで何も変えずに確定しても自動の名前は固定しない。新規タブの画面には付けられない。名前は `TabInfo.userTitle` に持ち (`tabs.json` にも書く。Move… でも引き継ぐ。コマンドラインの `--title` で開いたタブも、最初からここに入る)、タブバー・閉じる確認・LLM に渡す「他のタブの名前」では `autoTitle` より優先する (`tab-bar.ts` の `tabNameOverride`)。LLM のタブ名 (`autoTitle`) やシェル・エージェントが付ける題 (`title`) は裏で更新され続けるが、表示は利用者の名前のまま。続きから始めるセッションの一覧 (`session-summaries.json`) には、確定した時・チャットタブの `onStateChange` (最初のメッセージで ID ができた時を拾う。同じ ID と名前は `sessionTitleSaved` で二度書かない)・要約を保存する時に利用者の名前を書く (名前を外した時は、一覧の名前が利用者の名前のままなら LLM の名前か空に戻す。`session_summary_save` の `replaceTitle` で、空の名前でも前の名前を残さずに書き、名前も要約も空なら記録を消す) (同じセッションを名前の無い別のタブで開いて要約が作られると、そちらの名前で上書きされる)。ホバーの説明の先頭にも出す。空にすると名前を外して自動の名前に戻る。整形は `normalizeUserTitle` (制御文字と連続する空白を 1 つの空白に、100 文字まで)
- 裏のタブにポインターを載せると、遅延なしでタブの直下に吹き出しを出す (CYBERNEURA-DEV-1533、`TabTooltip.svelte`)。中身はタブバーに出ている名前 (利用者か LLM の名前)・元の題 (接続先付き)・返事待ちと、要約 (`TabInfo.userSummary`、無ければ `TabInfo.summary`。要約バーの表示中も出す)。上向きのツノでタブを指し、ウィンドウからはみ出さないよう横にずらす。横スクロールで一部だけ見えているタブは見えている範囲の中央を指す (位置の計算は `tab-tooltip-position.ts`、vitest。cyberneura/astragal の CYBERNEURA-DEV-1467 と同じ見た目)。HTML の `title` はネイティブの遅延があり位置も選べないので、裏のタブからは外し、前面のタブだけに従来どおり残す。どのタブに載っているかはページの `hoveredTab` で、前面になった・名前の入力欄を出した・キーを打った・スクロール・ウィンドウを離れた・リサイズ・押した時に消える。`position: fixed` で `pointer-events: none`。ほかのタブの名前が変わると幅が変わるので `layoutKey` で置き直す。リモート Chrome で部品だけを描いて位置とツノを確かめた。**実機確認は未実施**
- 非アクティブタブは `visibility: hidden`。`display: none` だとサイズ 0 で、ターミナルの cols / rows が最小値まで縮む
- ターミナルと入力エリアは常に同じ大きさで置いたままにし、チャットタブと新規タブの画面はその上に重ねる。前面のタブの種類で入力エリアを出し入れすると、裏にあるターミナルの cols / rows が変わるため。重ねる側には z-index が要る (ACE のガターが z-index: 4 で上に出る)

### 設定の GUI と config_override_command (CYBERNEURA-DEV-1302)

- **`config_override_command`** (`config_override.rs`): config.yaml のトップレベルに書いたコマンドを実行し、stdout の YAML を再帰マージする (取得側が優先、マッピングは中へ、それ以外は丸ごと置き換え)。Astragal / QuickLLM と同じ挙動: shlex で分解してシェルを介さない、60 秒でタイムアウトして子を kill、PATH に Homebrew を補う、取得 YAML の `config_override_command` は再帰取得しない、stderr はエラーに載せるが stdout (秘密) は載せない。`tabSummary.apiKey` を 1Password に置く用途
- `load_config` は同期のまま呼ばれる (呼び出し元が多い) ので、取得結果はキャッシュする (`CACHE`、キーはコマンド + config.yaml の mtime + 世代)。失敗は 60 秒だけキャッシュ。**取得に失敗した時とマージ結果が設定として読めない時は、ローカルの config.yaml だけで動く** (eprintln。理由は Settings 画面に出る)。手でファイルを書き換えると mtime で読み直す
- Settings 画面: アプリのメニューの **Settings…** (Cmd+,、`menu_action` の `open_settings`) で開くモーダル。対象は `startupCommand` / `workingDirectory` / `restoreTabs` / `startupTab` / `targets` (接続先のリストの編集) / `tabSummary` の各項目 / `config_override_command`。フォームの論理は `settings-form.ts` (vitest)、読み書きは `settings.rs` (Tauri 非依存、単体テストあり)。コマンドは `get_settings` / `save_settings` / `test_config_override_command` / `open_config_file` / `reveal_config_file`
- **ローカルのファイルだけを読み書きする。** 保存はロックの中でファイルを読み直し、変えたキーだけを差し替える (`targets` と `startupTab` は丸ごと)。受け付けるキーは `settings::EDITABLE_KEYS` だけ。保存の前に変更後の設定全体を Config へのデシリアライズと `target::build_targets` に通し (`validate_config_doc`)、通らなければ書かない。override の値はローカルへ書き戻さない (秘密が平文で落ちる)。override が与えるキーはフォームで読み取り専用、バックエンドも拒否する
- **Settings を開く・保存する時はコマンドを実行も待機もしない** (`config_override::cached`)。結果が無い (未読み込み・読み込み中) か失敗している間は、コマンド以外をロックし (`OVERRIDE_UNKNOWN_KEYS`)、Load / Retry を押した時だけ実行して待つ。保存したら `config_override::invalidate` (世代を進めるだけでロックは取らない。ロックはコマンドの実行中ずっと握られているので、取りに行くと保存が返らなくなる)
- **秘密はフロントに返さない** (`tabSummary.apiKey` は `secretsSet` に名前だけ)。入力は「1Password から取得 (推奨)」(override に書く YAML と `op read` の例をコピー) か「直接入力」。Test は上書きするキーの件数だけを返す
- 形式は YAML のまま。保存は構造から書き直すのでコメントが消える: コメントのあるファイルは一度確認し、初回の上書き前に `config.yaml.bak` (600、書き切ってから rename、既にあれば触らない) を残す。一時ファイルは一意な名前を `create_new` で作り、config.yaml が symlink ならリンク先 (多段のリンク切れでも最後) を書く。逃げ道は「Open config file」と「Show in Finder」
- 接続先のフォームで扱わないキー (`opBridge`) は `TargetForm.extra` に入れてそのまま書き戻す (kubernetes に切り替えたら落とす)
- モーダルはフォーカスを自分に移す (`ChatTab` の Esc / Cmd+F は、タブの外にフォーカスがあるキーを無視する。フォーカスが body に落ちると Esc で応答を止めてしまう)
- 反映: 新しいタブ・接続先の一覧は次に読んだ時から。`tabSummary` の `enabled` / `display` / `intervalSeconds` と `startupTab` / `restoreTabs` は起動時に読むので再起動が要る
- **実機確認は未実施**

### タブ名と要約 (CYBERNEURA-DEV-1198)

cyberneura/astragal の同じ機能 (CYBERNEURA-DEV-1197) と同じ設計。

- **既定は無効** (`tabSummary.enabled`)。画面の中身を外へ送るので README に送る範囲を書いてある。フロントには `get_tab_summary_config` が `enabled` / `display` / `intervalSeconds` だけを返す (`FrontendTabSummary`。`Config` の Serialize もこれを通すので、API キーは書き出されない)。フロントは起動時に 1 回読み、`tab_summary_generate` は毎回 config.yaml を読み直す
- **CLI の provider はツールを全部切って起動する。** ターミナルの出力もエージェントの会話も任意の文字列を含む。Claude Code は `--tools "" --strict-mcp-config --setting-sources "" --no-session-persistence`、Codex は `--disable shell_tool / unified_exec / code_mode_host / view_image / image_generation / apps / plugins / remote_plugin / browser_use / in_app_browser / computer_use / multi_agent`、`-c web_search=disabled`、`--ignore-user-config` (`~/.codex/config.toml` の `mcp_servers` は `--disable` では消えない)。read-only の sandbox でもファイルは読めるので sandbox だけに頼らない。2026-11-05 に codex 0.156 で、これを全部切ると `/etc/hostname` を読めないこと (`view_image` は画像パスのファイルを読み、`code_mode_host` は `functions.exec` の JS) を確かめた。知らない feature 名を渡すと codex は `Unknown feature flag` で起動を断る (要約が失敗するだけで、緩む方には倒れない)。モデルの「使えるツール」の自己申告は当てにならないので、確かめる時は実際にファイルを読ませる
- 要約用の Claude Code / Codex は sandbox を必須にする。Claude は `--settings` で `sandbox.enabled: true` / `failIfUnavailable: true` / `allowUnsandboxedCommands: false`、Codex は `--sandbox read-only -c approval_policy=never` を指定する。Claude の managed settings は `--settings` より優先される。ツールの無効化も維持する
- CLI は常に手元で、`target::pipe_command(&Target::local(None), 空の一時ディレクトリ, argv)` + `claude_sessions::run_with` で起動する (対話ログインシェル経由、rc の出力は捨てる。チャットタブのエージェントと同じ経路)。テキストは全部標準入力で渡す。Codex の応答は `-o` のファイルから読む。CLI の起動は `CLI_LOCK` で 1 本にする
- OpenAI / Anthropic の API は reqwest 0.12 (tauri が引いている版) に `native-tls` を足して使う (TLS は macOS の Security.framework)
- 名前の幅 (全角 10 / 半角 20) と重複は Rust (`clean_title` / `make_unique`) で揃える。幅は East Asian Wide の主な範囲で近似している (`char_width`)
- いつ送るかは `TabSummarizer` (Tauri にも DOM にも依存しない。vitest でタイマーを差し替えてテストしている): `touch` から 5 秒動きが無ければ、タブごとに `intervalSeconds` に 1 回、全体で同時に 1 本。待ち行列に入った後に `touch` されたら列から外して待ち直す。前回と同じ文字は送らない (失敗した時は覚えず、次の `touch` の後に送り直す)。チャットタブは応答の途中 (`ChatTab.isBusy`) は送らない (ストリーミングは項目の数が変わらないので `touch` されず、5 秒で静かに見える)
- `touch` はターミナルタブが `onWriteParsed` (`TerminalSessionOptions.onOutput`)、チャットタブが項目の数と `busy` の変化 (`ChatTab` の `onActivity`。ストリーミングの差分では呼ばない) で呼ぶ。中身はターミナルが `TerminalSession.recentText` (通常バッファの末尾 120 行)、チャットが `ChatTab.summaryText` (`chatSummaryText`: 利用者とアシスタントの文とツール名。思考と注記は入れない)
- 名前は `TabInfo.autoTitle` に持ち、あれば `title` の代わりにタブバーに出す (元の `title` はホバーの説明に残る)。要約は `TabInfo.summary`。`display: tooltip` は前面のタブのホバーの説明の下に足し (`tab-bar.ts` の `tabSummaryTitle`。裏のタブは吹き出し `TabTooltip.svelte` に出す)、`bar` はタブバーの下に常に 3 行分の高さの欄を置き、収まらない分は省略記号にする (要約の長さで高さを変えると、ターミナルの rows が動く)
- バーを出しているかはページの `summaryBar` (起動時に `display` から決める) で、チャットタブの ⋮ メニュー (`chat/ChatMenu.svelte`。CYBERNEURA-DEV-1205) の Show summary bar で起動中だけ切り替えられる (config.yaml は書き換えない)。バーを隠している間はホバーの説明に出す (`display` の値ではなく `summaryBar` で分ける)。`tabSummary` が無効なら項目は押せない。ターミナルタブにはヘッダーが無いので、切り替えはチャットタブからだけ
- 失敗したら名前は変えず、要約の場所に理由を出す
- **利用者が指定した要約** (`TabInfo.userSummary`。コマンドラインの `--summary` だけが入れる): `userTitle` と同じ考え方で、表示 (要約バー・吹き出し・前面のタブのホバーの説明) は `tab-bar.ts` の `tabSummaryOverride` で `summary` より優先する。LLM の `summary` は裏で更新され続ける (名前も要約も指定したタブでも LLM への送信は止めていない。生成に失敗した理由も `summary` に入るので、要約を指定したタブでは見えない)。`tabs.json` に `userSummary` として書き、Move… でも引き継ぐ。セッションの一覧 (`session-summaries.json`) には、`TabSummarizer` の `apply` (`session-summaries.ts` の `preferUserNaming`) と `saveUserNamingToSession` (利用者の名前と同じきっかけ。名前が無く要約だけの時は空の名前で書き、Rust が前の名前を残す。起動時は記録の読み込みより先に書くことがあるので、読み込んだ名前は `mergeLoadedSessionSummaries` で残す) が指定した要約を書く。**画面から変える・外す手段は無い** (タブを閉じるまで残る)
- 要約バーを実際に出しているかはページの `summaryBarShown` (`tabSummary` が有効で `summaryBar`)。前面のタブのホバーの説明に要約を足すかはこれで分ける (`tabSummary` が無効で `display: bar` の時、バーは出ないので、`--summary` の要約はホバーの説明に出す)
- **セッションごとの記録** (`session_summaries.rs`、`chat/session-summaries.ts`): チャットタブの名前と要約は、セッション ID をキーに `session-summaries.json` (設定ファイルと同じディレクトリ、0600、`tab_state::save_to` で別名に書いて rename) にも書き、`SessionPicker` で記録の題の代わりにタブ名、その下に要約 (2 行まで) を出す。記録の題はホバーの説明に残す。絞り込み (`filterSessions`) は記録の題・タブ名・要約を改行でつないで探す。Rust は保存のたびにロックの中で読み直して 1 件だけ差し替え (名前が空なら前の名前を残す)、新しい 1000 件まで残す。JSON として読めないファイルは作り直す (表示のためのキャッシュ) が、読み込み自体の失敗 (権限など) では書かない (空から書くと全件が消える)。一覧の選択は行番号ではなく ID で持つ (絞り込み中に要約が届いて一致が増えると、行番号が別のセッションを指す)。`TabSummarizer` の「前回と同じ中身は送らない」は key も含めて比べる。ID は英数字と `-` `_` だけ受け付ける。ページは起動時に読み込み (`tabSummary` が無効でも前に覚えたものは出す)、保存のたびにメモリの Map も差し替えて各 `ChatTab` に渡す
- 保存のキーは `TabSummarizer.track` の 4 つ目の引数 (`ChatTab.sessionKey()`: `session?.sessionId || processResume`) を、中身を取るのと同時に読んだもの (`apply` の `key`)。生成は数秒〜数十秒かかり、その間の `/clear` や別のセッションへの切り替えで ID が替わるので、結果が返った時に読むと取り違える。`claude -p --resume <ID>` の init の `session_id` は元と同じ ID (2.1.333 で確認)。続きから開いた直後 (init の前) は、並べた過去の会話から要約して `processResume` に書く。失敗の結果 (`error`) は書かない
- **実機確認は未実施。** Rust は抜き出したクレートで単体テストと、このホストの claude / codex を `pipe_command` 経由で実際に呼ぶ結合確認をした。fm と API の provider は呼んでいない

### タブの復元

- 開いているタブの状態を `tabs.json` (設定ファイルと同じディレクトリ。`tab_state.rs` の `tab_state_load` / `tab_state_save`。Rust は中身を解釈しない。別名に書いてから rename) に書き、起動時に開き直す。形は `tab-state.ts` (`SavedState`、`version: 1`)。設定の `restoreTabs: false` で無効 (`get_startup_settings` が `startupTab` と一緒に返す。無効なら読まないだけでなく書きもしない (`restoreEnabled`)。ファイルは自分だけが読める 0600 で作る (下書きが入る))
- **終了時ではなく、変わるたびに書く。** Cmd+Q の `RunEvent::Exit` ではフロントは動けない (WebView が先に壊れる)。ページの `saver` (`SaveScheduler`) が 1 秒の間引きで `saveTabState` を呼び、変わり続けていても 5 秒に 1 回は書く。前回と同じ文字列なら書かない。きっかけは、タブの並び・前面・cwd・タブ名と要約・サブターミナルの有無 (`$effect`)、チャットタブの `onStateChange` (`snapshot` に入るものの変化)、ターミナルの出力 (シェルの中の `cd` を拾うため。保存する時に `shell_cwd` で読む)、ターミナルの入力エリアの変化。終了の直前 1 秒ほどの変化は失われる
- チャットタブの `snapshot()` が返す `resume` は、記録がディスクにあると分かるセッションだけ: この起動で利用者のメッセージを送っていれば (`items` に `user`) 今の `session.sessionId`、そうでなければ `processResume`。Claude Code は最初のメッセージまで記録を書かず、`claude -p --resume <無い ID>` は `No conversation found with session ID` で終了する (2.1 系で確認)。永続セッションは `attach` (persistentId) で繋ぎ直す (`ChatTab` の `initialAttach`。`startSession(resume, attach)`)。`cwd` は cwd 欄 (Restart と同じ起動になる)
- 開き直すのは `restorableTabs` が通したものだけ: 設定から消えた接続先と、その接続先で使えないエージェントのタブは落とす (ローカルに寄せると、別の接続先のセッションをローカルで続けてしまう)。永続セッションは ssh の Claude 以外では普通のタブにする。設定を読めない時 (`get_targets` の `error`) は落とさずそのまま開き、保存したタブにローカル以外のもの (`needsTargetConfig`) があればその起動では書かない (`saveSuspended`)。消えたのか読めないだけなのか分からず、リモートのタブは開けない (チャットタブは起動の失敗を出して残るが、ターミナルタブは `openTerminal` が取り除く) ので、書くと `tabs.json` から消える。保存したタブが 1 つ以上あればそれを開き、無ければ `startupTab` (CLI の要求は、開き直したタブの後ろに足す)
- 開き直している間 (`restoring`) は書かない (途中の状態で上書きしない)。サブターミナルはタブを全部開いてから順に `openSideTerminal` で開く (幅は計算し直し。ウィンドウを広げるのは 1 つ目だけ)。LLM のタブ名と要約は `TabInfo` に戻す
- ターミナルタブは新しいシェルを開くだけ (画面の中身は戻らない)。`TabInfo.terminalAgent` に起動したものを持つ (`agent` はチャット用で、ターミナルタブでは `claude` の固定値が入っている)

### 下書きを失わない (CYBERNEURA-DEV-1368)

チャットタブの入力欄に書いて、まだ送っていない文字を失わないための 2 つの仕組み。対象はチャットタブだけ。

- **閉じる前の確認** (`CloseTabConfirm.svelte`): Cmd+W とタブの × は `requestCloseTab` を通り、入力欄に空白以外の文字 (`drafts.ts` の `hasDraft`) があれば確認を出す。裏のタブの × なら、先にそのタブを前面に出す。最初のフォーカスは Cancel (誤って押した Cmd+W の続きで打った Enter で閉じない)。確認を出している間の Cmd+W は無視する (メニューのアクセラレータはキーリピートするので、2 回目で閉じると押しっぱなしで素通りする)。タブが切り替わったら確認を取り下げる。Cancel / Esc の後は `ChatTab.focusInput` で入力欄に戻す。フォーカスを確認に移すのは、`ChatTab` の Esc (応答の中止) がタブの外のキーを無視するため (Settings 画面と同じ)。Esc は window の capture で拾って止める
- **下書きの記録** (`chat/drafts.ts`、localStorage の `beckwell:chat-drafts:<設定ファイルのパス>`): 2 つを持つ
  - `closed`: 下書きを残したまま閉じたタブの文字 (接続先ごとに新しい 30 件)。確認で「閉じる」を選んだ時にタブを取り除く前に書き、その接続先で次に開くチャットタブの入力欄に戻す (`takeDraftFor`。新しいものから 1 つ)。戻すのは新規タブの画面と起動時のタブだけで、コマンドラインから開くタブ (スクリプトから使った時に結果を変えない)、Move… の入れ替え、開き直すタブには入れない
  - `open`: 今開いているチャットタブの下書き。タブごとの ID (`TabInfo.draftId`。`tabs.json` にも `draftId` として書く) 付きで、下書きの無いタブも空の文字で載せる。`syncOpenDrafts` が、チャットタブの `onStateChange` とタブの増減のたびに、間引かずにすぐ書く (前回と同じ文字列なら書かない)。`tabs.json` (1〜5 秒の間引き、`restoreTabs: false` なら書かない) より新しい
- 起動時に `reconcileDrafts` が前回の `open` を片付ける:
  - 開き直すチャットタブに同じ ID の `open` があれば、その文字を下書きにする (空なら下書きなし。送った後・消した後に落ちた時に、`tabs.json` に残った古い下書きを戻さない)
  - `closedIds` (下書きを `closed` へ移して閉じたタブの ID。`pushClosedDraft` に ID を渡すと覚える) にあるタブは下書きなし。閉じた直後、`tabs.json` が書き直される前に落ちると、閉じたタブが古い下書きごと `tabs.json` に残っているため (文字は `closed` の側にある)。`closedIds` はここで空にする
  - どちらでもなければ `tabs.json` の下書き (この仕組みが入る前の `tabs.json`、localStorage を使えなかった起動)
  - どのタブにも対応しない `open` (`restoreTabs: false`、設定から消えた接続先、`tabs.json` に書かれる前に落ちた新しいタブ) は `closed` へ回る。**文字や接続先で突き合わせて別のタブへ入れない** (別の会話に下書きを出さない)
- 記録に書けない時 (localStorage を使えない・容量超過): 開いているタブの分は黙って諦める (`tabs.json` は別に書かれる)。閉じる時は、確認を「残せなかった」の文面に変えてもう一度確かめる (`closeConfirm.unsaved`、ボタンは Close Anyway)。閉じた下書きはその起動の間だけメモリに残る。**書き込みが途中から失敗し始めた時は、記録に古い `open` が残り、次の起動で `tabs.json` の新しい下書きより優先される** (版の比較はしていない。localStorage が丸ごと使えない時は記録が空なので `tabs.json` に戻る)
- キーを設定ファイルのパス (`get_settings` の `configPath`) ごとに分けるのは、接続先の名前が設定ファイルの中でだけ一意なため (`BECKWELL_CONFIG` で別の設定を読ませた起動で、同じ名前の別のサーバーに下書きを出さない)。パスを読めない時は共通のキー。パスは `BECKWELL_CONFIG` に書かれたままの文字 (相対パスなら相対のまま) なので、別のディレクトリから同じ相対パスで起動した 2 つの設定は分かれない
- `closed` は接続先の名前がキーのオブジェクトで、名前は利用者が付ける。読む時は `closedOf` (`Object.hasOwn`)、書く時は `withClosed` (`Object.fromEntries`) を通す (`constructor` や `__proto__` という名前で壊れない)
- 確認を出している間、後ろの入力欄がフォーカスを取ることがある (エージェントの起動や画像の取り込みが終わると `ChatTab` が入力欄へフォーカスする)。`CloseTabConfirm` は window の `focusin` を見て取り戻す。Cancel の後に入力欄へ戻すのは、確認が画面から外れてから (`tick`)
- `tabs.json` に乗せず localStorage に置くのは、`restoreTabs: false` でも記録するためと、Rust を足さずに同期で書けるため。SvelteKit の snapshot は sessionStorage に置くページ遷移用の仕組みで、アプリを起動し直すと残らないので使っていない
- `ChatTab.draftText()` は、入力欄 (ACE) ができるまでは開く時に渡された文字を返す (`snapshot()` もこれを使う)。その間に保存が走ると、戻したばかりの下書きを空として書いてしまうため
- ページは vitest で mount できないので、論理は `drafts.ts` (`drafts.test.ts`) と `CloseTabConfirm.svelte` (`close-tab-confirm.svelte.test.ts`) に寄せてある。ページを通した流れ (確認 → 閉じる → 新しいタブに戻る、打った直後・消した直後の再読み込み、`restoreTabs: false`、記録に書けない時) は、`build/` に `__TAURI_INTERNALS__` のモックを差して Chrome で確かめた。**実機確認は未実施** (WKWebView の localStorage がアプリの異常終了の直前の書き込みをどこまでディスクに残すかを含む)

### 接続先

`config.yaml` の `targets` に、ローカル以外の接続先を書く。ローカル (`local`) は書かなくても常に選べる。

```yaml
targets:
  - name: amedeo
    ssh: ytyng@amedeo.example.com      # ssh に渡す接続先
    workingDirectory: ~/workspace      # 任意
    forwardAgent: true                 # 任意。ssh のエージェントフォワーディング (ssh だけ。既定は false で -a を渡す)
    opBridge:                          # 任意。op-bridge の逆トンネル (ssh だけ)
      remoteHome: /home/ytyng          # 接続先のホームディレクトリ (絶対パス)
      host: amedeo                     # 任意。Mac 側のソケット名 (省略時は name)
  - name: york
    kubernetes:
      kubeconfig: ~/.kube/config-klimt # 任意
      context: microk8s                # 任意
      namespace: ytyng                 # 任意
      deployment: york-agent-deployment
      container: main                  # 任意
    workingDirectory: /workspace
    agents: [claude]                   # 任意。その接続先で使えるエージェント (claude / codex / opencode。省略時は全て)
    skipPermissions: true              # 任意。権限確認を飛ばして起動する (既定は false)
    avatar: ~/Pictures/york.png        # 任意。タブと会話の先頭に出すアイコン (http(s) の URL も可)
```

- 検証は `target::build_targets`。`ssh` と `kubernetes` はどちらか一方だけ。`-` で始まる値は拒否する (ssh / kubectl のオプションとして解釈され、`-oProxyCommand=...` なら任意のコマンドを実行できるため)
- 外したエージェント (pi。CYBERNEURA-DEV-1573) の名前は、`target::drop_removed_agents` がデシリアライズの前に設定から取り除く (`agents` から落とし、`startupTab.agent: pi` は `startupTab` ごと既定に戻す)。前の版で書いた設定が 1 か所の `pi` で丸ごと読めなくなるのを避けるため。`agents` が空になった接続先は、全てを許さず設定の誤りにする。`tabs.json` の pi のチャットタブは読み飛ばし、ターミナルタブは下書きを残すため Shell で開き直す
- `agents` に無いエージェントは、新規タブの画面で選べない (`get_targets` が接続先ごとの `agents` を返し、`tab-spec.ts` の `agentChoices` が判定する)。`start_shell` / `agent_start` も `Target::check_agent` で断る。素のシェルは常に開ける
- `skipPermissions: true` の接続先では、エージェントを権限確認なしで起動する。足す引数は `target.rs` の `Agent` が持つ: Claude は `--dangerously-skip-permissions` (チャットもターミナルも)、Codex はターミナルが `--dangerously-bypass-approvals-and-sandbox`、チャットの `codex app-server` にはそのフラグが無いので `-c approval_policy="never" -c sandbox_mode="danger-full-access"` (`thread/start` の既定になる。codex 0.162 で確認)。チャットは `agent_argv`、ターミナルは `remote_pty_script` / `pty_initial_input` で足す。フロントの `codex.ts` は変えていない (承認方針を渡さない設計のまま)。`get_targets` が `skipPermissions` を返し、新規タブの画面は Claude / Codex のボタンの右上に `Yolo` の印を出す。ローカルは `targets` に書けないので対象外。Claude の `--dangerously-skip-permissions` でも `AskUserQuestion` は `can_use_tool` で届く (2.1.305 で確認)。手元の `~/.claude/settings.json` に `permissions.defaultMode: auto` があると、init イベントの `permissionMode` は `auto` のままになる (フラグが無い時は `default`、素の設定にフラグを付けると `bypassPermissions`)。Claude Code は root では `--dangerously-skip-permissions` を拒否する (`IS_SANDBOX=1` で通る)
- `forwardAgent: true` の ssh の接続先は `ssh -A`、それ以外の ssh は `ssh -a` (`connector`)。無効の時も `-a` を明示して、`~/.ssh/config` の `ForwardAgent yes` を効かせない。Kubernetes の接続先に書くと `build_targets` が拒否する
- `opBridge` の ssh の接続先は、タブが開いている間続く ssh (ターミナルタブの `pty_command`、チャットタブのエージェントの `agent_pipe_command`) にだけ `-o ControlPath=none -R <remoteHome>/.op-bridge/beckwell-<pid>-<時刻>-<連番>.sock:~/.op-bridge/<host>.sock` を足す (`connector` の `op_bridge_dir`、`op_bridge_forward`)。`ControlPath=none` は、接続共有の親接続に転送を載せないため (載るとタブを閉じても転送が残る)。記録の読み書きや一覧の取得などの短い ssh (`pipe_command`) には足さない。sshd は切断時にソケットのファイルを消さないので、短い ssh に付けると終わるたびに使えないソケットが接続先に残る。転送先の名前を ssh ごとに変えるのも同じ理由 (同じ名前だと、サーバーが `StreamLocalBindUnlink yes` でない限り次の接続が bind に失敗する)。接続先の op-bridge は繋がらないソケットを消して、生きているものを探す。Mac 側のソケットが無い (daemon が動いていない) 時は何も足さない。`:` と `\` (ssh が `-R` の解釈でエスケープとして消費する) と空白を含むパスは `build_targets` が断る。Kubernetes の接続先に書くと拒否する
- `avatar` (CYBERNEURA-DEV-1146、`avatar.rs`) は http(s) の URL か、手元の画像ファイルの絶対パス (`~/` 可。png / jpg / gif / webp。SVG はスクリプトを含められるので断る)。`build_targets` が解釈し、それ以外の値は設定の誤りにする。フロントは `target_avatar(target)` に接続先の名前だけを渡し、Rust が config.yaml に書かれたファイルを 2MB まで読んで data URL で返す (URL はそのまま返す)。WebView から任意のパスを読める口を作らないため、asset プロトコルは使わず、パスも受け取らない。ページはタブを開くたびに読み直して `avatars` に持ち、タブバー (`tab-bar.ts` の `tabLabel` が先頭の `<接続先>: ` を落とし、`tabHoverTitle` がホバーの説明に名前を残す) とチャットタブの会話の先頭 (`ChatTab` の `avatar`) に出す。img の読み込みに失敗した src は `brokenAvatars` に入れて名前の表示に戻す。URL の画像は WebView が直接読む (CSP は設定していない。`referrerpolicy="no-referrer"`)
- パイプで繋ぐ ssh (チャットタブ、記録の読み書き) には `ServerAliveInterval=15` / `ServerAliveCountMax=4` を付ける。回線が黙って切れた時に、1 分ほどで ssh が終わって `agent_exit` が届く (永続セッションの Reconnect が出る)
- 設定を読めない時、新規タブの画面は理由を表示し、接続先はローカルだけになる。ローカルは既定値で使える
- 手元で起動する `claude` / `codex` / `ssh` / `kubectl` も、対話ログインシェル (`-lic`) 経由にして探す (チャットタブは `target::launch_script`、リモートのターミナルタブは `pty_command` の `$SHELL -lic 'exec "$@"'`)。GUI から起動したアプリはシェルの PATH を引き継がず、PATH を `.zshrc` で通しているコマンドは非対話のログインシェル (`-lc`) では見つからないため。`pnpm tauri dev` はターミナルの PATH を引き継ぐので、この種の不具合は dev では再現しない。確かめる時は `env -i HOME=$HOME SHELL=$SHELL PATH=/usr/bin:/bin` のように PATH を落として実行する
- Kubernetes の pod は `kubectl exec deploy/<名前>` に選ばせる
- チャット (リモート): `ssh -T -o BatchMode=yes` / `kubectl exec -i` で、`target::launch_script` が作る sh スクリプトを実行する。スクリプトは作業ディレクトリへ移動し、対話ログインシェル (`-lic`) 経由でコマンドを exec する。PATH を `.zshrc` でしか通していないサーバーがあるため。rc ファイルの出力が JSON 行に混ざらないよう、rc の実行中は標準出力と標準エラーを捨て、exec の時に fd 3 / 4 から戻す。rc には標準入力も見せず (fd 5 に退避)、rc が `cd` しても exec の前に元のディレクトリへ戻る。途中は全て exec なので、起動したプロセスの PID が最後のプログラムの PID になる
- bash 3.2 (macOS の `/bin/bash`) は対話ログインシェルの起動時に fd 3 以降を閉じる。スクリプトは先に fd 3 へ書けるかを試し、書けなければ非対話のログインシェル (`-lc`) で起動する。このため rc ファイルは 2 回実行される
- リモートで作業ディレクトリの指定が無い時、`agent_start` は `cwd: null` を返す (相手に接続した時のディレクトリで、手元からは分からない)。チャットタブは cwd 欄を空のままにし、タイトルはエージェントが報告する作業ディレクトリ (Claude は init イベントの `cwd`、Codex は `thread/start` の応答の `cwd`) から付ける
- ターミナル (リモート): PTY で `ssh -t` / `kubectl exec -it` を起動し、`target::remote_pty_script` が作る sh スクリプトを相手で実行する。スクリプトは作業ディレクトリへ移動し、選んだエージェント (`claude` / `codex`) を対話ログインシェル経由で実行し、それが終わるとログインシェルに移る。シェルが開いてからコマンドを打ち込む方法は取らない (ssh がパスワードやホスト鍵の確認を尋ねた時、先に送った入力がその応答として読まれるため)
- ターミナル (ローカル): シェルが開いた後に最初の入力を送る。cwd を指定した時は、`cmd.cwd` で起動し、`cd -- "$BECKWELL_CWD"` も打ち込む (rc ファイルの cd から戻すため)。ディレクトリ名は環境変数 `BECKWELL_CWD` で渡し、打ち込まない (キー入力として送ると、クォートしても名前の中の制御文字を行エディタが編集キーとして解釈し、後ろの文字がコマンドとして実行される)。Shell を選んだ時は `startupCommand`、Claude / Codex を選んだ時はそのコマンドだけ
- リモートの claude にはシグナルを送れない。タブを閉じると手元の `ssh` / `kubectl` を止め (永続セッションは中継だけが終わり、claude は動き続ける。「永続セッション」の節)、相手の claude は stdin の EOF で実行中のツールを止めてから自分で終了する (amedeo で、ツール実行中に切って 10 秒ほどで終了することを確認済み)

### サブターミナル

- タブ (チャットタブとターミナルタブ) の右に開く、もう 1 つのターミナル。開いているかはタブごとに持つ (`TabInfo.side`: `shellId` / `generation` / `cwd` / `width`)。新しいタブでは閉じている。チャットタブはヘッダーのアイコン、ターミナルタブは右上に重ねた半透明のアイコン (ホバーで不透明) で開く。閉じるのは区画の ✕ (チャットタブはヘッダーのアイコンでも)
- ページは、タブの中身の列 (`mainElement`。ターミナル・入力エリア・チャットタブ・新規タブの画面) の右に、ドラッグできる境と、全タブのサブターミナルを置く列を並べる。列の幅は前面のタブのもの。裏のタブのサブターミナルは自分の幅のまま隠す (列に合わせると、切り替えるたびに cols が変わる)。前面のタブにサブターミナルがあるかで中身の列の幅が変わるので、裏のターミナルタブの cols はタブを切り替えると変わる
- シェルは `start_shell` の `plain: true` で起動する (startupCommand を送らない)。ID はタブと同じ採番 (`nextTabId`)。接続先はタブと同じ。cwd は、チャットタブなら起動した時のディレクトリ (無ければエージェントが報告したもの。起動の途中は決まっていないので、開くボタンを押せない)、ターミナルタブなら `shell_cwd` (ローカルのシェルが今いるディレクトリ。macOS は `proc_pidinfo` の `PROC_PIDVNODEPATHINFO`、Linux は `/proc/<pid>/cwd`。`lsof` は GUI から起動したアプリでは LANG が無く、ASCII 以外を `\xNN` にエスケープするので使わない) か、開いた時のディレクトリ。どれも無ければ接続先の既定。出力と終了のイベントは `SideTerminal` が自分で購読する (購読してから起動する)。リモートで終了コードが 0 でなければ閉じずに残す
- 開く時、`planSidePane` が作業領域 (`currentMonitor().workArea`) の右と左の空きから、広げる幅 (中身の列の幅の半分。`MIN_PANE_WIDTH` (400) 以上) を決める。空きが足りない時、最大化・全画面の時、ほかのタブのために既に広げている時は、広げずに中身の列を 2:1 に分ける (`splitPaneWidth`。広げる時も中身の半分を足すので 2:1)。広げたのはどのタブか (`widening`) を 1 つだけ覚え、そのタブのサブターミナルを閉じた時 (タブごと閉じた時、Move… でタブを入れ替えた時も) `restoredWindow` で、大きさが広げた時のままなら元に戻す (動かした分は残す)。位置と大きさは外寸 (`outerPosition` / `outerSize`) で計算し、`setSize` は内寸を取るので外寸との差を引いて渡す (`setWindowRect`)。広げる・戻す処理は `serializeWindow` の列で 1 つずつ行う (別のタブから続けて開いた時や、閉じてすぐ開いた時に、途中の大きさを読まないように)。`core:window:allow-set-size` / `allow-set-position` の権限が要る
- ChatTab の window のキー処理 (Esc、Cmd+F) は、ChatTab の外 (サブターミナル) で押されたキーには反応しない
- 開いた直後だけサブターミナルにフォーカスを移す。タブが前面に出た時は、そのタブの入力欄が受け取る
- `SideTerminal` の表示の切り替えは `$effect` で `active` を先に読む (`terminal?.setActive(active)` は、`terminal` が null の初回に `active` を読まず依存に入らない)
- 検索 (CYBERNEURA-DEV-1174): サブターミナルの中で Cmd+F (macOS 以外は Ctrl+F) を押すと、区画の右上に検索バーを出す。Enter / Shift+Enter (Cmd+G / Cmd+Shift+G) で次 / 前、Esc で閉じる。キーは区画のルートの keydown を capture で拾い、xterm に届く前に止める (G は検索バーが開いている時だけ。Esc は検索バーの中だけで、ターミナルの Esc はアプリに渡す。macOS の Ctrl+F は readline に渡す)。ChatTab の Cmd+F は区画の外のキーしか拾わないので二重に開かない。探すのは `@xterm/addon-search` (`TerminalSession.find` / `clearFind`。強調は addon の decorations で、`allowProposedApi` が要る)。件数は addon の `onDidChangeResults` で受け、出力が増えると addon が数え直す。強調は `TERMINAL_FIND_HIGHLIGHT_LIMIT` (1000) までで、超えると `+` を付ける。addon は行の文字のキャッシュを改行・カーソル移動・リサイズでしか捨てないので、`onWriteParsed` のたびに非公開の `_destroyLinesCache` を呼ぶ (addon の数え直しより先に走るよう `loadAddon` の前に購読する。astragal と同じ対処)。閉じても今の一致の選択は残す (Cmd+C でコピーできるように。addon が予約した 200ms 後の数え直しを非公開の `_highlightTimeout` で取り消す)。検索中は `TerminalSession` の最上部からの自動スクロール (1 秒ごとのポーリングと `write` の後) を止める (先頭近くの一致へ移ると viewportY が 0 になり、最下部へ戻されて見えなくなる)。開く時にターミナルの 1 行の選択があれば検索語にする

### ターミナルタブと PTY の対応

- タブ ID はフロントが採番して `start_shell(id, generation, target, agent)` に渡す。invoke が返る前に届く `terminal_output {id, data}` を振り分けるため
- Rust 側は `Sessions { map, generation, highest_tab_id }` を 1 つの Mutex で持つ。`reset_shells` (フロント初期化時) が残っているシェルを全て終了して世代を進め、古いページの `start_shell` は世代不一致で拒否する。タブ ID は再利用しない
- シェルが終了すると `terminal_exit {id, code}` を送り、フロントがタブを取り除く。リモートの接続先で終了コードが 0 でない時は、タブを残して `[process exited (code N)]` と書く (接続の失敗の理由を読めるようにするため)
- 入力はタブごとの `sync_channel` + 専用書き込みスレッド。フロント側も `TerminalSession.inputQueue` で `start_shell` → resize → 入力を直列化する (Tauri の invoke は独立タスクなので、並行に投げると到着順が保証されない)
- `createTerminalTab` は `terminal.start()` を `terminal.open()` より先に呼ぶ。open 前に届いた出力は `preOpenOutput` に溜める

### チャットタブとエージェントのプロセスの対応

Rust (`agent_process.rs`) はエージェントを子プロセスとして起動し、stdin / stdout の JSON 行を `agent_write` / `agent_event` で中継するだけで、中身は解釈しない。JSON の組み立てと解釈は、フロントの `src/lib/chat/` がエージェントごとに行う。

| エージェント | 起動するコマンド | 通信 |
|---|---|---|
| Claude | `claude -p --input-format stream-json --output-format stream-json --verbose --include-partial-messages --permission-prompt-tool stdio` (ローカルでは `--chrome` も) | stream-json |
| Codex | `codex app-server` | stdio の JSON-RPC (改行区切り。`jsonrpc` フィールドは無い) |

`ChatTab` は起動のたびに `ChatProtocol` を作り直す (スレッド ID など、プロセスごとの状態を持つため)。`ChatProtocol` に渡す `ChatHost` はプロセス ID を覚えていて、再起動後に届いた前のプロセスの応答では画面の状態を書き換えない。

Claude (`claude.ts`):

- ローカルの接続先では `--chrome` を付ける (`agent_argv`)。`-p` モードでは Claude in Chrome が既定で無効で、付けた時だけ MCP の `claude-in-chrome` が `connected` になり `mcp__claude-in-chrome__*` のツールが載る (2.1.305 で確認)。リモートには手元の Chrome 拡張が届かないので付けない。ターミナルタブは対話セッションなので既定で有効
- バックグラウンドのタスク (`run_in_background` の Bash、バックグラウンドのサブエージェントなど) は、`system` / `background_tasks_changed` (`tasks` に動いているものの一覧そのもの: `task_id` / `task_type` (`local_bash` / `local_agent` など) / `description` / `start_time` (ミリ秒)。終わると空の一覧) で届く (2.1.353 で確認)。エンジンは届くたびに一覧を丸ごと置き換え、`ChatHost.setBackgroundTasks` で知らせる。この一覧を送らない版のために、`task_started` (`is_backgrounded: true` だけ) で足し、`task_notification` と終わった状態の `task_updated` で引く。ターンの `result` はタスクが終わる前に届き、タスクが終わると Claude Code が自分から次のターンを始める。`ChatTab` は一覧があれば入力欄の下に `BackgroundTasks.svelte` (Claude Code の画面の下の「N background tasks」に倣った 1 行。押すと種類・説明・動いている時間の一覧を入力欄の上に重ねて開く) を出す。開いた時に一覧へフォーカスを移し、Esc は開いている一覧の中だけで拾って閉じる (WebKit はボタンを押してもフォーカスを移さないので、移さないと Esc が入力欄や `ChatTab` の Esc に届いて応答を止める。window で拾うと Settings・確認・検索バー・補完の Esc まで奪う)。一覧にフォーカスがあるまま閉じた時 (Esc、ボタン、最後のタスクが終わって消えた時) だけ入力欄へフォーカスを返す。プロセスごとのものなので、起動し直した時、`agent_exit`、End で消す。ただし永続セッションの回線が切れただけの時と、同じセッションへの Reconnect では、接続先で動き続けているので最後の一覧を残す (再生で置き換わる。エンジンは再生の間は知らせず、`beckwell_live` で最後の状態を知らせるので、再生の途中で切れても途中の一覧に入れ替わらない。一覧を送らない版の再生では開始時刻が分からず、時間を出さない)。タブバーの丸には反映しない (タスクが動いていても、ターンが終われば緑)
- `result` の `total_cost_usd` は、プロセスを起動してからの累計 (ターンごとの額ではない。2 回送って確かめた)。`result` の項目には前の `result` との差を出す。永続セッションの再生も起動からの `result` を順に流すので、差は合う。API の価格で計算した額で、サブスクリプションで使っている時の請求額ではない
- ツールの権限確認は `control_request` (`can_use_tool`) で届き、画面の Allow / Deny から `control_response` を返す。取り下げ (`control_cancel_request`。Remote Control で別の端末から答えた時など) が届いたら、その権限確認・質問を `cancelled` にして閉じる (こちらの返事を書いている途中に取り下げられ、書き込みに失敗した時も閉じたまま)。未対応の `control_request` にはエラーを返す (返さないと Claude Code が待ち続ける)
- 利用者への質問 (`AskUserQuestion`) も `can_use_tool` で届く (`tool_name` が `AskUserQuestion`)。`questions.ts` が `input.questions` を解釈して `question` の項目にし (解釈できなければ普通の `permission` の項目)、画面で選んだ答えを `updatedInput` の `answers` (質問文 → 答え。複数選択は `, ` 区切り、自由記述はその文字) に足して `allow` で返す。Decline は `deny`。単一選択では自由記述が選択肢の代わりになる (両方は送らない)。自由記述を書いた後に選択肢を押すと、文字はエンジンが `aside` に退避し (`text` は空になるので、退避を出さない Kayoiji の画面は、選んでいる間は前と同じに見える。押し直した時は、戻った文字が欄にも答えにも入る)、画面は薄く出して送らない。入力欄を押す・文字を打つ・選んでいる選択肢を押し直すと、選択を外して自由記述に戻る (Tab で通り過ぎただけでは戻さない。Submit へ Tab で移る途中で答えが変わらないように)。選択式 (`choice`) のほか、`kind` が `text` / `number` の質問 (入力欄だけ。`number` は `min`..`max` の外では送れない) にも対応している。質問の補助行は `description`、数値の初期値は `defaultValue` (Claude Code 2.1.292 のスキーマ)。中止 (Stop) の時は、返事待ちの質問も Decline で返してから `interrupt` を送る

- 起動直後に `control_request` の `initialize` を送る。応答に、使えるスラッシュコマンド (スキルを含む。`name` / `description` / `argumentHint`) とモデルの一覧が入っている。init イベントにも `slash_commands` はあるが、最初のメッセージを送るまで届かない。`initialize` を送った後も、権限確認は `can_use_tool` で届く
- スラッシュコマンドは、利用者のメッセージとしてそのまま送れば Claude Code が処理する (`/model <名前>`、`/compact`、`/context`、`/usage`、`/clear`、スキル)。結果はアシスタントの応答として届く。存在しないコマンドは、ただの文章としてモデルに渡る
- `/clear` を送ると `conversation_reset` が届くので、画面の項目を消す。新しいセッション ID は次の init イベントで届く
- `ChatHost.write` は、前の書き込みが終わってから次を投げる (invoke は並行に投げると到着順が保証されない)
- モデルの選択欄を起動中に変えると、`control_request` の `set_model` を送る (既定に戻す時は `default`)。結果は `<local-command-stdout>` で囲まれた利用者のメッセージとして届くので、注記として出す
- ターミナルの画面で選ぶコマンド (`/resume` など) は stream-json には無い。`/resume` は `ChatTab` が送信の前に拾い、過去のセッションの一覧を会話の途中でも出す
- stream-json で使える control_request の種類は、実行ファイルの文字列から探せる (`strings <claude の実体> | grep -oE 'subtype:"[a-z_]+"' | sort -u`。リクエストの形は前後の文字列を見る)
- 対話画面だけのコマンドのうち `/remote-control` (`/rc`)・`/sandbox`・`/status`・`/permissions`・`/plan` は、stream-json に送ると `isn't available in this environment` としか返らない (2.1.333 で確認)。エンジンの `claude-commands.ts` が、代わりに control_request (`remote_control`、`get_sandbox_dialog`、`get_status`、`list_permission_rules`、`set_permission_mode`) で行い、コマンドと結果 (Markdown) を `command` の項目にする (`user` にすると、応答の途中に送った時にストリーミング中のターンを区切ってしまう。タブの要約にも入らない)。`ChatProtocol.hostCommands` (補完に足す) と `runCommand` (行ったら `{ ok }`、扱わないものは null)。`ChatTab` は `matchesCommand` で見分け、列に積まず busy にもせずに行う (応答の途中でも送れる)。コマンド同士は 1 つずつ行う (Claude Code は前の要求の完了を待たずに次を処理するので、`/rc` の直後の `/rc off` が先に済んでから接続が成立することがある)。`command` と注記だけの間は、会話が始まっていないとみなす (過去のセッションの一覧を出したまま)
- Remote Control の状態は `system` / `bridge_state` (`ready` → `connected`。`failed` / `policy_disabled` は切れた) と、`remote_control` の応答の `session_url` から `ChatHost.setRemoteControl` で知らせ、ヘッダーの `RC` (クリックで URL を開く) に出す。永続セッションでは、再生された前の接続の応答 (ID が `command-rc-on-` / `command-rc-off-` で始まる) からも戻す。URL は `https:` のものだけ受け付ける。`/rc` を送った時点で `connecting` として知らせ、失敗したら前の状態に戻す (`persistentFresh` は戻さないので、`/rc` に失敗しただけの新しい永続セッションも、タブを閉じた時に終わらせない。一覧の ✕ で終わらせる)。この接続で時間切れにした要求の、遅れて届いた応答では状態を変えない (前の接続の要求の応答は、ID の基数で見分けて反映する)。コマンドを行っている間 (`commandsRunning`) に送ったメッセージは列に積み、済んでから送る (`/plan` を追い越さない)。`runCommand` の結果の `ok` が false (エージェントが断った、時間切れ、使い方の誤り) なら列を保留にする (`/plan` に失敗したのに、plan のつもりの指示を前のモードで送らない)。`/sandbox on` / `off` を断った時と書けなかった時も保留にする。添付を待つ間にコマンドが済んでも、押した時に行っていればその指示は列に積む。起動し直すと `commandsRunning` を 0 に戻し、前のプロセスのコマンドは数えない。Move は sandbox の切り替え中は押せない。Remote Control を繋いだ永続セッションは、タブを閉じても、別のセッションに切り替えても終わらせない (`persistentFresh` を下ろす。claude.ai から送られたメッセージは `in.jsonl` に残らず、接続先の未使用の判定では分からないため)。claude.ai から送られたメッセージがこちらの画面にどう届くかは確かめていない
- 権限のモードは init / `system`・`status` の `permissionMode` と initialize の `current_permission_mode` から `setPermissionMode` で知らせ、`plan` の時はヘッダーに `Plan` を出す。`/plan off` は `/plan` の前のモードに戻す (覚えていなければ `default`。永続セッションに繋ぎ直すと忘れる)。モードの切り替えは前の応答を待ってから行う (応答の前に送った `/plan off` を捨てない)
- `/sandbox on` / `off` は `update_settings` では変えられない (`keys not allowed: sandbox`) ので、`ChatHost.setSandbox` でアプリに任せ、ヘッダーの `Sandbox` と同じく設定ファイルに書いて起動し直す。リモートの接続先では `setSandbox` を渡さない (表示だけ)。Remote Control を繋いでいる間は切り替えない (起動し直すと切れるうえ、別の端末から始めたターンは busy にならないので、それを止めてしまう)。設定を書いている間 (`sandboxChanging`) に送ったメッセージは列に積み、列も送らない (書き終えた後の起動し直しで、そのターンを止めないように)。積んだ指示は、Restart と同じく起動し直した後も保留のまま (Resume で送る)。`/sandbox on` / `off` は起動し直しを待たない (待つと後続のコマンドが止まる)。起動し直しの途中に待っていたコマンドは、前のプロセスの側で失敗して何も出ない

OpenCode (エンジンの `acp.ts`。`opencode acp`):

- ACP (Agent Client Protocol) の stdio の JSON-RPC 2.0。`initialize` → `session/new` (続きは `session/load`) でセッションを始め、メッセージは `session/prompt` (応答がターンの終わり)。中止は `session/cancel`
- モデルと続きのセッションは起動の引数に足さず、フロントが ACP の要求で選ぶ (`agent_argv` は `opencode acp` だけ)
- 権限の確認は OpenCode の設定 (`permission`) に従う。既定ではほとんど確認しない。`skipPermissions` は効かない (新規タブの画面も Yolo を出さない)
- 作業ディレクトリが分からないリモートでは `cwd: "."` で始め、`session/list` から本当のパスを知る
- 検証の記録は `docker/agent-test/` の環境で取った (下の「OpenCode の検証環境」)

Codex (`codex.ts`):

- 起動後に `initialize` → `initialized` → `thread/start` を送り、スレッド ID を受け取ってから送信できるようになる (`ready`)。メッセージは `turn/start`
- `thread/start` には承認の方針・サンドボックス・モデルを渡さず、相手の `~/.codex/config.toml` の既定に従う。チャットタブのモデルの選択欄は出さない
- 通知の `item/started` / `item/*/delta` / `item/completed` を、項目の ID で対応づけて画面の項目にする。`turn/completed` で応答待ちを解く。`error` 通知で `willRetry` が false の時も解く (その後 `turn/completed` が届かないことがあるため)
- 自分のスレッド以外の `threadId` を持つ通知は捨てる
- 承認は、サーバーからの要求 `item/commandExecution/requestApproval` / `item/fileChange/requestApproval` で届く。Allow は `accept`、Deny は `decline` (コマンドの要求で `availableDecisions` に `decline` が無い時は `cancel`) を返す。未対応の要求にはエラーを返す
- プロトコルの定義は `codex app-server generate-json-schema --out <dir>` で出せる

過去のセッションの続き:

- チャットタブは、エージェントが `ready` になると `ChatProtocol.listSessions()` で起動したディレクトリの過去のセッションを引き、会話が始まるまで (画面の項目が注記だけの間) 一覧を出す。選ぶと、プロセスを起動し直す (`startSession(resume)`)
- Claude: `agent_start` の `resume` が `claude --resume <ID>` になる。stream-json は過去の会話を送ってこないので、一覧も会話も、Claude Code がディスクに残した記録 (`${CLAUDE_CONFIG_DIR:-~/.claude}/projects/<作業ディレクトリの英数字以外を - にした名前>/<ID>.jsonl`) から読む
- 記録は Rust の `claude_sessions` コマンドが読む。`agent_start` と同じ `target::pipe_command` で sh スクリプトを実行するので、リモートの接続先でも同じ経路になる (1 回ごとにログインシェルの起動を挟む)。フロントは `agent_start` と同じ `cwd` を渡す。20 秒で打ち切る
- 一覧のスクリプトは、新しい 200 件について `@@session <ID> <更新時刻>` の行と、題になる行 (`custom-title` / `ai-title` / `last-prompt` の、それぞれ最後のもの。4000 文字を超える行は除く) を出す。題はこの順に優先する (`claude-sessions.ts` の `parseSessionList`)。題の行は `LC_ALL=C grep -a -E` で先に抜いてから awk に渡す (macOS の awk は記録を丸ごと読むと 1 秒に 15MB ほどしか進まず、93 件 / 145MB で 11 秒かかった。grep を挟むと 1 秒。`-a` が無いと、NUL のある記録で grep が「Binary file matches」とだけ出す)
- 一覧の絞り込み (`SessionPicker.svelte`、`session-filter.ts` の `filterSessions`): 見出しの入力欄に打つたびに、読み込み済みの一覧を絞り込む (接続先には問い合わせない)。空白で区切った語を全て満たすものを残し、語は題の部分一致か ID の前方一致。全角と半角 (NFKC)、大文字と小文字は区別しない。ID を部分一致にしないのは、`add` や `dead` のような 16 進の文字だけの語で題を探した時に、関係ないセッションが ID の途中で一致するため。入力のどこかに完全な UUID があれば、その ID のセッションだけにする (`claude --resume <ID>` や記録のファイルのパスを貼っても選べる)。ID で一致した行は ID を琥珀色にする。↑ / ↓ で行を選び、Enter で続きを始める (IME の確定の Enter では始めない)。Esc は入力を消し、空なら入力欄へフォーカスを戻す (`ChatTab` の window の Esc には渡さない)。絞り込んでいる間は、一覧の高さを絞り込む前のまま保つ (行が減って縮むと、末尾まで送ってある会話ごと、打っている欄が画面の中で動く)。`/resume` を入力欄から直接送った時は絞り込みの欄にフォーカスを移す。起動時に出る一覧、列から送られた `/resume`、一覧を待つ間に入力欄へ打ち始めていた時、待つ間にフォーカスがタブの外 (Settings、サブターミナル) へ移っていた時は移さない (打っている途中の入力を奪わない)。選んでいる行は、欄に入った時・絞り込みを変えた時・↑ / ↓ で、一覧の見える範囲に入れる (Enter で始まるのは選んでいる行。`scrollIntoView` は外側の会話まで動かすので、一覧の `scrollTop` だけを動かす)
- 会話のスクリプトは、利用者とアシスタントの行のうち 60000 文字以下のものを、最後の 800 行だけ出す (貼り付けた画像などの巨大な行と、長い会話の古い部分は出ない)。`claude.ts` はこれを通常のメッセージと同じ処理で画面の項目にし、並べ終えてから `ready` にする
- Codex: 一覧は `thread/list` (起動したスレッドの `cwd` で絞る。新しい 100 件。`limit` はそれより大きくしても 100 に丸められる。codex 0.171 で確認)、続きは `thread/start` の代わりに `thread/resume` を送り、応答の `thread.turns` のうち新しい側の 100 ターンを画面の項目にする (応答そのものは全ターンを含む)。記録のファイルは読まない

セッションを別の接続先へ移す (Claude だけ。`claude_transfer.rs`、`chat/transfer.ts`):

- ヘッダーの Move… で、移す先の接続先 (`agents` に claude があるもの) とディレクトリを選ぶ。ソースコードは移さない (利用者が push / pull で揃える前提)
- `claude_session_transfer` が、移す元で記録を読み (`claude_sessions` と同じ `pipe_command` + sh スクリプト。git の状態の行の後に `@@record` の行、その後に記録の本体)、移す先の sh スクリプトの標準入力に流す。移す先は一時ファイルに書いて大きさを照合してから `mv` で置く (途中で切れた記録で上書きしない)。同じ ID の記録があれば `.jsonl.bak` に残す。記録のディレクトリ名は移す先の `pwd -P` から作るので、移す元とディレクトリのパスが違ってもよい。120 秒で打ち切る
- Claude Code は、記録を別のディレクトリの記録のディレクトリへ移しても `--resume` で続きになる (記録の中の `cwd` が古いままでも構わない。2.1 系で確認)
- 移せたら、ページがそのタブを、移す先で `resume` 付きで起動するチャットタブに入れ替える (`onMoveSession` → `createChatTab`。古いタブのプロセスは破棄で止まる)。git の状態の比較 (`transferNotes`) は、続きの会話を並べ終えてから注記として出す (`pendingNotes`)。入力欄には、それまでの会話のパスが古い場所のものだと知らせる下書き (`movedSessionMessage`) と、移す前の下書き・送っていない列の指示を入れる (入れ替えで消えないように)
- 持っていく下書きに手元で添付した画像の印 (`[@/...]`) があり、ローカルからリモートへ移す時は、相手が読めないことを注記で知らせる (`attachmentNote`。画像は写さない)
- 選んでいるモデルは移した先のタブに渡す (`initialModel`。`--model` で起動する)。画像を取り込んでいる間 (`pendingBatches`) と、添付の完了を待って送ろうとしている間 (`sending`) は移さない。記録を移している間 (`moving`) は、画像の貼り付け / ドロップ・送信・列の自動送信・Restart・sandbox の切り替え・モデルの切り替えを止める (写した記録に入らない会話を作らない)
- 移す元の記録は消さない。移せなかった時は、元のタブがそのまま使える
- 移すのは `<ID>.jsonl` だけ。セッションのディレクトリ (`<ID>/` のサブエージェントの記録など) は移さない

sandbox の状態 (ローカルの Claude だけ):

- ヘッダーに `Sandbox` / `No Sandbox` を出す。値は `claude_sandbox_status` が設定ファイルの `sandbox.enabled` から読む。stream-json の init イベントには sandbox の状態が無い
- 値の決まり方は Claude Code 自身に合わせる。Claude Code は設定をキーごとに重ねるので、強い順に見て、`sandbox.enabled` を持つ最初のファイルの値になる。どこにも無ければ無効
  1. リポジトリのルートの `.claude/settings.local.json`
  2. 作業ディレクトリ (claude を起動したディレクトリ) の `.claude/settings.local.json`
  3. 作業ディレクトリの `.claude/settings.json`
  4. `~/.claude/settings.json`
- リポジトリのルートは、作業ディレクトリ (symlink は解決する) から上へ辿って最初に `.git` を持つディレクトリ。linked worktree は本体のリポジトリに、submodule はそれ自身になる。ホームディレクトリ自体がルートの時、bare リポジトリの worktree、git の管理外では、作業ディレクトリを使う。ルートと作業ディレクトリの間のディレクトリと、ルートの `.claude/settings.json` は読まれない
- worktree を本体へ読み替えるのは、リンクが本物の時だけ (Claude Code も同じ)。`.git` が symlink でない通常のファイルで、管理ディレクトリが `<本体>/.git/worktrees/` の直下にあり、その `gitdir` が worktree の `.git` を指し返していること (満たさない時は、その `.git` のあるディレクトリをルートにする)。`.git` ファイルを置くだけで別のリポジトリの設定を読み書きさせないための確認なので、外さない
- 実効値は `claude sandbox status` (JSON 1 行の `enabled`) で確かめられる。決まり方を変える時は、これと突き合わせる。managed settings・`--settings`・`CLAUDE_CONFIG_DIR` は見ていない
- 設定は Claude Code の外 (ターミナルの `/sandbox`、定期的に有効へ戻すツール) からも変わるので、起動した時・応答が終わった時・タブが前面に出た時に読み直す
- `Sandbox` のクリックと `/sandbox off` (`/sandbox on` は有効にする) で、`claude_sandbox_set` が上の 1 のファイル (`/sandbox` が書くのと同じ場所。無ければ作る) に `sandbox.enabled` を書き (他のキーは残す。JSON として読めないファイルは上書きしない。別名で書いてから置き換える)、同じセッションの続き (`--resume`。まだ会話が無ければ新しいセッション) としてプロセスを起動し直す。起動済みの claude が設定の変更を拾うかは確かめていないので、起動時に読ませている
- 2 の側に書いても、1 に値があれば負ける。1 に書くので、同じリポジトリの他のセッション (別のサブディレクトリ、worktree) の sandbox も無効になる
- `.claude` や `settings.local.json` が symlink の時と、`settings.local.json` が読み取り専用の時は、書かずにエラーにする (リンクの先がリポジトリの外だと、別の場所の設定を書き換えることになる)。読む時は symlink を辿る (Claude Code も辿る)
- 設定ファイルも `.git` のまわりのファイルも、通常のファイルだけを読む (FIFO などは無視する。表示のたびに読むので、止まらないようにする)
- 応答待ちの間は押せない (起動し直すと、実行中のターンが止まる)
- リモートの接続先は、設定ファイルが手元に無いので対象外

画像の添付 (`attachments.ts`、`attachments.rs`):

- 入力欄への画像のペーストは、ACE より先に `editorElement` の capture の `paste` で拾う (`clipboardData.items` の `image/*`。ACE の `paste` イベントは文字列だけ)。本体は `invoke('save_attachment', Uint8Array, { headers: { 'x-extension': ... } })` の raw body で Rust に渡し (`tauri::ipc::Request` の `InvokeBody::Raw`。JSON の base64 を経由しない)、Rust が `std::env::temp_dir()/beckwell/attachments/<ミリ秒>-<pid>-<連番>.<拡張子>` に書く (2 階層とも 0700 で、symlink や他人のものなら使わない。ファイルは `create_new` + 0600)。印 `[@<パス>] ` は、保存を待つ間に文字を打たれてもずれないよう ACE のアンカーで覚えた位置に入れ、1 つ入れるたびにアンカーをその後ろへ進める (アンカーは入れた文字の左に残るので、進めないと複数の画像の順が逆になる)。前の添付が終わる前に次のペースト / ドロップが来た時は同じアンカーを使う。添付は 1 つずつ順に処理し、`send` はその完了を待つ (待つ間は入力欄を読み取り専用にして、打った文字が今の送信に混ざらないようにする)。終わった時にタブが前面でなければフォーカスを戻さない
- ウィンドウへのドロップは `+page.svelte` の `onDragDropEvent` が受け (Tauri の `dragDropEnabled` が既定で有効なので、HTML の drop イベントは来ない)、チャットタブなら `ChatTab.insertPaths` に渡す。ドロップされた順にカーソル位置へ入れ、画像 (png / jpg / jpeg / gif / webp) は `import_attachment` で tmp に複製して印に、それ以外はパスのまま (空白を含めば引用符で囲む)
- リモートの接続先は手元の tmp を読めないので、画像を複製せずパスのまま足し、ペーストは注記だけ出す
- tmp の画像は消さない (OS の一時ディレクトリの掃除に任せる)

スラッシュコマンドの補完 (`slash-commands.ts`):

- ACE の `ext-language_tools` の補完に、自前の completer だけを渡す (Markdown の単語の補完は出さない)。1 行目の行頭が `/` + コマンド名の途中の時だけ候補を返す
- completer の `identifierRegexps` に `/` `:` `.` `-` を足している。既定では単語の区切りになり、`plugin-dev:create-plugin` のような名前の途中で絞り込みが切れる
- 候補は、チャットタブのコマンド (`/resume`) + エージェントが報告したコマンド。Codex は報告しないので `/resume` だけ

Markdown の表示 (`markdown.ts`):

- 利用者のメッセージとエージェントの応答 (`user` / `text` の項目) を、marked で HTML にして `{@html}` で差し込む。思考・ツールの入出力・注記は素の文字のまま
- WebView は Tauri のコマンドを呼べて、CSP も設定していない。エージェントの出力にはファイルや Web ページの内容が混ざるので、差し込む HTML でスクリプトを実行させない。本文中の HTML タグは文字として見せ (marked の `html` レンダラーでエスケープ。インラインの `<pre>` / `<script>` / `<style>` より後ろの文字は marked がエスケープせずに出すので、`text` レンダラーでも行う)、その上で DOMPurify に marked が出すタグと属性だけを通させる
- 画像は読み込まず、リンクにする (表示するだけで外部へアクセスが飛ぶのを避ける)
- 行頭から始まる `<details>` / `<summary>` だけは文字にせず、`div.details` / `div.summary` にする (折りたたまない)。中身は Markdown として解釈する。閉じていない `<details>` (ストリーミング中) は末尾までを中身にする。対応する `</details>` を探す時、本文のコード (フェンス・コードスパン) の中のタグと、行の途中の `<details>` は数えない (インデントのコードブロックと、行をまたぐコードスパンの中は数えてしまう。引用の中で閉じていないフェンスは、引用が終わった後もフェンスとして扱う。境界がずれても、崩れるのはその項目の中だけ)。入れ子は 8 段までで、それより深いものは文字のまま (1 段ごとに中身を走査し直すため)
- リンク先は `href` ではなく `data-href` に入れる (DOMPurify のフックで移す)。`href` のままだと、右クリックのメニューなどクリック以外の経路で WebView がそのページへ移動でき、移動先のページはアプリのコマンドを呼べる。クリックは `ChatTab` が受けて、`http(s):` / `mailto:` だけを `openUrl` で開く。それ以外 (相対パスなど) は何もしない
- 1 つの改行は改行として見せる (`breaks`)
- 整形済みテキスト (Markdown のコードブロック、ツールの入出力・権限確認の `<pre>`) には、ホバーで右上に出るコピーボタンを付ける (CYBERNEURA-DEV-1178、`chat/copy.ts`)。`<pre>` とボタンを `div.code-block` に並べ、Markdown は `code` レンダラーで包む (DOMPurify は `button` と `aria-label` を通す。本文中の `<button>` は他の HTML タグと同じく文字になる)。クリックは `ChatTab` の会話の click で受け、`<pre>` の `textContent` を `navigator.clipboard.writeText` (拒まれたら `execCommand('copy')`) でコピーし、3 秒 (`COPIED_MS`) チェックマーク (`.copied`) にする。アイコンは `app.css` の mask で描き、ボタンの中身は空 (会話の検索や選択したテキストに混ざらないように)
- エージェントの応答 (`text` の項目) は、ホバーで右上に「Copy as Markdown」のボタンを出す (CYBERNEURA-DEV-1513、`chat/CopyMarkdownButton.svelte`)。表示した HTML ではなく項目の元の Markdown (`item.text`) をそのままコピーし、3 秒チェックマークにする。ストリーミング中も出す (切断で `streaming` のまま残った応答もコピーできるように)。見た目は `.copy-code` と同じだがクラスは `.copy-reply` に分ける (`.copy-code` は会話の click でエンジンの `handleCopyClick` が拾い、隣の `<pre>` を探すため)。応答の先頭のコードブロックのボタンと重ならないよう、`.reply-block` は右に 28px の余白を取ってボタンを本文の外に置く。クリップボードへの書き込みは `chat/clipboard.ts` (エンジンの copy.ts と同じ処理。エンジンは他のアプリと共有しているので export を足していない)
- 見た目は `app.css` の `.markdown`。Tailwind の preflight が見出しやリストの既定の見た目を消すので、自前で付けている
- 項目 1 つの表示は `Markdown.svelte`。ストリーミング中は全文を解釈し直すことになるので、描画を 100ms に 1 回までに間引く (差分ごとに描画すると、処理量が応答の長さの 2 乗で増える)。ストリーミングが終わった時は、すぐに描画する

会話の中の検索 (`find.ts`、Cmd+F / macOS 以外は Ctrl+F):

- WKWebView にはページ内検索が無いので、会話の上に自前の検索バーを出す。Enter / Shift+Enter (または Cmd+G / Cmd+Shift+G) で次 / 前の一致へ移り、Esc で閉じる。一致の件数は `n/m` で出す
- キーは `ChatTab` が window の keydown を capture で拾う (前面のタブだけ)。ネイティブメニューは Cmd+F / Cmd+G を持たないので keydown がそのまま届く。入力欄の ACE も Cmd+F を自分の検索に使うので、先に拾って止める。Esc だけは bubble で拾う (フォーカスが検索バーの外にあっても閉じられるように。ACE が補完の一覧やマルチカーソルの解除に使った Esc は伝播が止まるので横取りしない)。**ネイティブメニューに Find を足すなら、アクセラレータと keydown が二重に発火しないようにすること**
- ハイライトは CSS Custom Highlight API (`CSS.highlights` + `app.css` の `::highlight(chat-find)` / `::highlight(chat-find-current)`) で塗り、DOM には触らない。`<mark>` で包むと、Markdown の描画やストリーミングのたびに作り直しになる。API が無い webview (macOS 14.2 / Safari 17.2 未満) は塗れないだけで、件数・移動・スクロールは動く。登録はページ全体で 1 つなので、前面に出たタブが自分の一致で塗り直す。最後に塗ったタブを `find.ts` が覚えていて、そのタブが閉じられたら (裏にいても) 消す (外された会話の DOM を Range が握り続けないように)
- 探すのは会話の項目 (ログの子要素) ごとに、見えている文字をつなげたもの。項目をまたぐ一致は作らない。閉じたツールの項目 (`<details>`) の中身、`aria-hidden` の飾り、`data-find-ignore` を付けた子要素 (過去のセッションの一覧、作業中の表示) は探さない。大文字と小文字は区別しない (正規表現の `giu` で探す。小文字にしたコピー同士の比較は `İ` のように長さが変わる文字でずれる)
- 検索バーを開いている間は MutationObserver で会話の変更 (ストリーミング、ツールの項目の開閉) を見て、次のフレームで探し直す。探し直しではスクロールしない (読んでいる場所がエージェントの出力に引っ張られないように)。一致がある間は、ストリーミングの描画による末尾への自動スクロール (`scrollToBottom`) も止める
- 一致は `FIND_MAX_MATCHES` (5000) で打ち切り、件数に `+` を付ける
- ターミナルタブには検索は無い (addon-search は `TerminalSession` が全てのターミナルに載せているが、検索バーはサブターミナルにしか無い)

応答の中止 (Stop ボタン / Esc):

- 応答待ち (`busy`) の間は Send ボタンが Stop になる。Esc でも止める (入力欄は ACE の keydown で拾い、補完の候補が開いている時は候補を閉じるのに譲る。会話の上で押した Esc は window で拾う。検索バーが開いている時の Esc は、検索を閉じるだけで中止しない)
- プロセスは止めず、プロトコルでターンだけを止める (`ChatProtocol.interrupt`)。リモートの接続先にはシグナルを送れないので、この方が同じ経路で効く。止めた後も同じプロセスで続けて送れる
- 止める前に、返事を待っている権限確認を Deny で返す (エージェントが応答を待ったまま中止を処理しないことがないように)
- Claude: `control_request` の `interrupt` を送る。実行中のツールのコマンドは Claude Code が止める (Bash の子プロセスが残らないことを 2.1 系で確認)。ターンは `result` (`error_during_execution`、`is_error: true`、`result` は空) で終わるので、中止を求めた後の `result` はエラーではなく `(interrupted)` の注記にする
- Codex: `turn/interrupt` (`threadId` + `turnId`) を送る。`turnId` は `turn/start` の応答か `turn/started` で届く。届く前に押された時は、届いてから送る。ターンは `turn/completed` (`status: interrupted`) で終わる。**`turn/interrupt` は実行中のコマンドを止めない** (codex 0.156 で、`python3 -c 'time.sleep(45)'` が中止後も残ることを確認)。始まって終わっていないコマンドがあった時は、同じスレッドの続き (`thread/resume`) としてプロセスを起動し直す (`ChatHost.restart`)。codex は SIGTERM で自分のコマンドも終わらせる
- 中止したターンの、ストリーミング中の項目と結果の無いツールは閉じる (`finishInterruptedTurn`)
- 10 秒たってもターンの終わりが届かなければ、押し直せるように戻して、Restart を促す注記を出す

指示の列 (`queue.ts`、`MessageQueue.svelte`):

- 応答待ち (`busy`) の間に Cmd+Enter か Queue ボタンで送った文は、送らずに `queue` に積む (`send` が分岐する)。添付の保存を待つ間に応答が終わっていても、送られる前の列が残っていればその後ろに積む (直接送ると先に積んだ指示を追い越す)。列は入力欄の上に `MessageQueue` が出し、各項目は textarea で送られるまで書き換えられる。`↑+` はその項目を 1 つ上の項目の末尾に空行を挟んで連結する (`mergeUp`)、`✕` は取り除く
- 送るのは `ChatTab` の `$effect` で、`canDispatch` (列が空でない / 保留でない / `busy` でない / `ready` / `responded` (今のプロセスから出力が届いた。Claude は最初の要求を書けただけで `ready` になるので、起動に失敗する時に指示を列から取り出して失わないため) / `running` / `starting` でない) が通るたびに `takeNext` で先頭を 1 つ取り出して `dispatch` に渡す。送ると `busy` になるので、次は応答が終わってから。空にされた項目は送らずに捨てる。`dispatch` は入力欄から直接送る時と同じ処理 (`/resume` の横取りを含む) で、`send` もこれを呼ぶ。`/resume` は busy にならないので、`dispatch` は列を保留にしてから一覧を出す (そうしないと列の続きがすぐ送られ、`sessionPickerRequest` が進んで一覧が消える)
- Stop (`interrupt`) と Start / Restart (`startSession`) は `queueHeld` を立て、列を自動では送らない (止めたのは次の指示を差し込むためなので、ターンの終わりで溜まっていた指示が走り出すと困る)。列の見出しに `held` と Resume ボタンが出る。解くのは Resume か、入力欄から直接送った時。空の列に積む時も解く (前の Stop の保留を、次に溜め始めた列が引きずらないように)。ただし `send` は押した時点の `busy` と保留の回数 (`holdSerial`) を控えていて、添付を待つ間に応答が終わっても列に積み、待つ間に Stop / Restart されていれば保留を解かない (Stop の前に書いた指示を、止まった直後に送らない)
- 列は画面の状態だけで、プロセスを起動し直しても (`/clear` でも) 消えない。項目は `MessageQueue` の中では書き換えず、コールバックで `ChatTab` が書き換える

永続セッション (ssh の接続先の Claude だけ。`persistent_session.rs`、`chat/persistent.ts`):

- 新規タブの画面の Session 行で選ぶ (`TabSpec.persistent`。`tab-spec.ts` の `persistentAvailable` が chat + claude + ssh の時だけ通す)。コマンドラインと `startupTab` からは選べない
- `agent_start` の `persistent: { id, attach }` で起動する。ID はフロントが `crypto.randomUUID()` で作る。claude の argv に `--replay-user-messages` を足し、`session_argv` が接続先で動かす sh スクリプトで包む (`pipe_command` / `launch_script` の経路はそのまま。attach の時は cwd に移らない)
- 接続先の `~/.beckwell/sessions/<ID>/` に、FIFO の `in`、`out.jsonl` (claude の stdout)、`in.jsonl` (送った行)、`pid`、`started` (claude の起動時刻)、`cwd`、`err`、`attach` (今の中継の sh と、その子の入力の転送 / tail の PID、tail の起動時刻)、`lock` (symlink。リンク先が握った sh の `PID:起動時刻`) を置く。`started` を置いてから `pid` を置く (一覧は `pid` の有無で対象を決めるので、書きかけを読ませない)。書けなければ (容量不足など) 起動した claude を止めて終わる (記録の無い claude は一覧にも出ず止められない)。claude は `setsid nohup` (setsid が無ければ nohup だけ) で起動し、stdin は FIFO を `<>` で開く (書き手がいなくなっても EOF にならない。amedeo の Linux で確認。macOS の接続先では確かめていない)
- 繋ぐたびに、前の転送が書いている途中の行を写し終える (`wlock` が外れる) のを待ってから (生きている転送が 10 秒放さなければ、live にせず終了コード 5)、`in.jsonl` の `control_response` と利用者のメッセージを `{"type":"beckwell_sent","payload":...}` で出し、`out.jsonl` を再生し (最後の `{"type":"assistant"` より前の `stream_event` は落とす。`result` の行は `{"duration_api_ms":...` で始まり type が先頭に来ない)、`{"type":"beckwell_live"}` を出してから、書きかけの行を含めて `tail -c +<n> -f` で続ける。入力は sh の `read` で 1 行ずつ FIFO に渡し、渡してから `in.jsonl` に写す (改行で終わっていない断片は渡さない。送っている途中で切れた行が、次の接続の最初の行と繋がって壊れないように。先に写すと、渡す前に切れた応答を答え済みとして再生してしまう)。転送は 1 行ごとに `attach` が自分の中継のものかを見て、違えば書く前に終わる。1 行の書き込みは `wlock` (`lock` と同じく、リンク先が握った転送の `PID:起動時刻` の symlink。握った転送が終わっていれば外す) で直列にし、握ってから持ち主を確かめ直す (引き継ぎの瞬間に、前の転送の書きかけと新しい転送の行が混ざらないように)。転送を始める前に `attach` に自分を書く (アプリは繋いだ直後に `initialize` を送るので、転送が最初の行を読む時点で持ち主が決まっていないと、引き継がれたと見て終わってしまう)
- 中継 (入力の転送と tail) は子プロセスにして 1 秒ごとに見張る。転送が終われば (PID の再利用で見誤らないよう、自分の子であることまで見る) (ssh が切れた) tail を止めて終わる。`attach` は消さない (持ち主を確かめてから消すまでの間に新しい接続の `attach` に替わっていると、それを消してしまうため。残った `attach` は次に繋いだ時の `detach` が片付ける。STOP の `unused` が見る「繋いでいる中継の sh」は、生きているかで判定するので、残った `attach` の死んだ PID は繋いでいないことになる)。claude が終われば、2 秒待って err の末尾を stderr に出し、`{"type":"beckwell_session_ended"}` を出してディレクトリを消す。別のタブの End / ✕ で終わらせられた時は、終了のスクリプトが `attach` を消すので、見張りのループは持ち主でなくなったと見て抜ける。抜けた後に claude が終わっていれば、引き継がれたのではないので `beckwell_session_ended` を出す (出さないと、繋いでいたタブに Reconnect が出る)。後から繋いだ方が勝つ (回線が黙って切れた時に、相手の sshd が気づくまで前の中継が残るため)。前の中継は、tail だけを止めて `attach` を消す。入力の転送は止めない (長い行を FIFO に書いている途中で止めると断片が残る)。転送も中継の sh も、`attach` が自分のものでなくなったのを見て自分で終わる (それで前の接続の ssh が閉じる)。セッションの起動 (ディレクトリを作った直後から)、引き継ぎ (前の中継の後始末から自分を `attach` に書くまで)、終了は `lock` (下記の symlink) で直列にする (同時に繋いだ 2 つが両方とも中継を残さないように。起動の途中を終了が終わったものと取り違えないように。未使用を確かめてから止めるまでの間に、別のタブが繋いで送らないように)。ロックは `ln -s` で作る symlink で、作るのと同時に持ち主 (`PID:起動時刻`) が決まる (`mkdir` + 持ち主のファイルだと、持ち主が空の瞬間がある)。握った sh が終わっていれば (起動時刻が合わない時を含む) すぐ奪う。生きていても 15 秒取れなければ、それがこのセッションの中継 (`ps -ww -o args=` に `beckwell-session (new|attach) <ID>`) であることを確かめて止めてから奪う (黙って切れた接続への再生の書き込みで詰まっていることがある。止めずに奪うと、詰まりが解けた後に中継が二重になる)。終了を握っている sh や、中継と確かめられない sh は止めずに待つ。奪う処理は `mkdir steal` で直列にし、その中で持ち主が確かめたものと同じ時だけ消す (別名に移して戻す方式は、戻す間に持ち主が放したロックを生き返らせる)。60 秒待っても取れなければ、繋ぐ時は終了コード 5、終了は失敗を返す。繋ぐ先が動いていなければ終了コード 3
- PID の再利用で別のプロセスを止めないよう、`alive` は記録した起動時刻と照合する。起動時刻は、`/proc` がある環境では `/proc/<pid>/stat` の starttime (起動からの tick。時計を合わせても変わらない)、無い環境では `LC_ALL=C TZ=UTC ps -o lstart=` (ssh は手元の `LANG` を送るので、固定しないと繋ぐ Mac によって形が変わる)。どちらも無ければ kill -0 だけ。止める時は SIGKILL の前にも照合する。前の中継の tail を止める `detach` は、tail の親 (`ps -o ppid=`) が記録した中継の sh で、tail の起動時刻も記録と同じ時だけ kill する。`ps -o lstart=` は桁を揃える空白を前後に付けるので落としてから比べる (`attach` から `read` で読み戻すと空白が落ち、比べると合わなくなる)。中継が自分の子を止める時も、親が自分であることを確かめる (`kid`)
- 照合が合わないのに PID が生きている時、一覧はディレクトリを消さずに一覧から外すだけにし、終了は止めずに失敗 (終了コード 4) を返す。照合を誤った時に、動いている claude のディレクトリを消すと、一覧にも出ず止める手段も無い claude が残るため
- `claude.ts` は、`options.persistent` の時、`beckwell_live` が届くまでを再生として扱う。再生の中の文字列の `user` (`--replay-user-messages` の写し) を利用者の項目にし、`control_request` は `beckwell_sent` で答え済みのものに `decision` (と質問の `answers`) を付ける。答え済みの未対応の要求には、もうエラーを返さない。`start()` は `initialize` を送ってから再生の終わりを待って `ready` にする。繋ぐたびに `initialize` を送ってよい (動いている claude に 2 回目を送っても success が返る。2.1.296 で確認)。再生の後に届く利用者のメッセージの写しは、この接続で送ったもの (`awaitingEcho`) と一致すれば並べない (ChatTab が送った時に並べ済み)。一致しないもの (切れる直前に前の接続で送ったものの、遅れて届いた写し) は並べる。スラッシュコマンドは `result` を返すが写しを返さない (2.1.308 で確認) ので、一致したものより前の送信は写しを待たない。busy は、返事 (`result`) をまだ受けていないターンの数 (`beckwell_sent` の利用者のメッセージの数 + この接続で送った数 + そのどちらにも無い写しの数 − `result` の数) で決め、再生の終わりで反映する (無ければ応答中のまま繋がる)。前の接続までのターンを写しではなく `beckwell_sent` で数えるのは、写しを返さないスラッシュコマンドの応答中に切れても busy に戻すため。写しは `beckwell_sent` の内容と突き合わせ、一致すれば数えない。数で決めるのは、遅れて届いた前のターンの `result` で、後に送ったメッセージの応答中に busy を解かないため
- `ChatTab` は `persistentId` を持つ。`agent_exit` で切れたら Reconnect (同じ ID に attach) を出し (新しく起動したセッションが `beckwell_live` の前に切れた時は、ssh や cd の失敗で接続先にセッションができていないので、起動の失敗として Start に戻す。できかけていた時のために `onlyUnused` で止める)、その間は Start / Restart を出さない (押すと繋ぎ直せるセッションを終わらせてしまう)。今と違うセッションで起動し直す時 (一覧から別のセッションへ attach、過去のセッションの続き、`/resume`) は、今のものを `persistent_session_stop` の `onlyUnused` で止める。使われていれば接続先に残り (`kept`。一覧から繋ぎ直せる)、注記で知らせる。使われていても終わらせるのは、繋いでいる間の Restart (`startSession` の `end`)、End、一覧の ✕ だけ。切れた後は別のタブが引き継いでいるかもしれないので、Restart は出さない。終わらせられなければ起動し直さず、ID を残す (End も同じ)。永続セッションがある間は、cwd 欄の Enter で起動し直さない。End はセッションを終わらせてタブを止める。タブを閉じても終わらせないが、このタブが新しく起動してまだ何も送っていないもの (`persistentFresh`) は、`onlyUnused` で止める。`persistentFresh` は、送った時と切れた時に下ろす。画面の項目では判定しない (繋ぎ直しの途中は、会話のあるセッションでも画面が空)
- `onlyUnused` (STOP_SCRIPT の `unused`) は、ロックを握ってから、誰かが繋いでいる (`attach` の中継の sh が、このセッションの中継として生きている) 間は 5 秒まで待ち (閉じたばかりのタブの中継は 1 秒ほどで終わる)、繋がっていなければ `in.jsonl` に利用者のメッセージ (`{"type": *"user"`) が無い時だけ止める。止めたかどうかを `stopped` / `kept` で返す
- attach の時、`agent_start` は cwd を返さない。cwd 欄は、一覧から選んだ時はそのセッションの cwd を入れ、Reconnect では今の値を残す (Restart と過去のセッションの続きを、そのディレクトリで起動するため)
- 会話が始まるまで、`persistent_sessions` が返す、接続先で動いているほかの永続セッションを一覧に出す (最初のメッセージ・cwd・更新時刻。一覧のスクリプトは、claude が終わったセッションのディレクトリを消してから出す。中継が繋いでいるもの (`lock` を握って再生している途中を含む) は、その中継が最後の出力を流し切ってから消すので触らない)。選ぶと attach、✕ で終わらせる
- 永続セッションのタブには Move… を出さない

共通:

- プロセス ID はタブ ID とは別の連番で、ページ (`+page.svelte`) が採番して各 `ChatTab` に渡す (`agent_start` が返る前に届くイベントを振り分けるため)。Restart のたびに新しい ID を使い、古いプロセスの残りイベントは ID の不一致で捨てる。`agent_event` などは全タブに届くので、各 `ChatTab` が自分の ID のものだけを拾う
- 新しい項目やストリーミングの描画で末尾へ送る (`scrollToBottom`) のは、会話の末尾を読んでいる時だけ (CYBERNEURA-DEV-1116)。位置 (下部の何 % か) では決めない (長い会話では「末尾の近く」が数画面ぶんになり、ホイール 1 回では抜けられずに次の描画で引き戻される)。ログの `scroll` イベントのたびに、前回の位置と比べて `chat/scroll.ts` の `shouldFollowBottom` で決め、`followBottom` に記録しておく (項目を足した後に測ると、増えた分だけ末尾から離れて見えるため): `scrollTop` が減ったら (利用者が上へ動かした。アプリ自身が上へ送るのは検索の一致へ移る `revealRange` だけで、その時に止まるのは意図どおり) 止め、下端から `FOLLOW_BOTTOM_PX` (32) 以内に戻ったら再開する。内容が縮んだ時 (ツールの項目を閉じた時) やウィンドウが伸びた時にブラウザが `scrollTop` を末尾へ切り詰めた分と、トラックパッドで末尾を行き過ぎて戻った分は、利用者の操作とは見ない。利用者が送った時・`/resume` の一覧を出す時・会話を消した時は末尾に戻す
- 最後の `result` の項目の後ろに、ターンが終わってからの時間 (`10 seconds ago` など。`formatElapsed`) を出す。段階が粗いので 10 秒ごとに描き直す。永続セッションの再生で届いた `result` は終わった時刻が分からないので出さない。検索の対象にはしない (`data-find-ignore`。項目の中の要素に付けても効く)
- フロントの初期化時に `agent_reset` を呼ぶ。残っているプロセスを全て終了させて世代を進め、これまでに使われた最大の ID と世代を返す。フロントはその次の ID から採番する
- フロントは世代を `agent_start(id, generation, target, agent, cwd, model, resume)` に添え、Rust は世代が違う要求 (再読み込み前のページが送ったもの) を拒否する。ターミナルタブの `start_shell(id, generation)` と同じ考え方
- `agent_start` は世代の検査から一覧への登録までロックを握る。起動と登録の間に全終了が走ると、一覧に無いプロセスを止められないため
- プロセスを止める経路: `agent_stop` (タブを閉じた時の `ChatTab` の `onDestroy` と、Restart)、`agent_reset` (ページ初期化)、`RunEvent::Exit` (アプリ終了)。タブを閉じた時に `agent_start` の応答待ちだった場合は、応答を受けた `ChatTab` が止める
- 終了は SIGTERM を送り、2 秒待って終わらなければ SIGKILL。SIGKILL だと claude が実行中のツールのコマンドを止められず、そのコマンドが残る。`agent_stop` / 全終了が作る終了待ちのスレッドは、アプリの終了時に全て join する
- stdout が閉じてもプロセスが終了しているとは限らないので、stdout を読むスレッドは終了を確認できるまでプロセスを一覧に残す (その間もタブを閉じる・アプリを終了する、のどちらからも止められる)。2 秒待っても終わらなければ、そのスレッドが終了させる
- `agent_exit` は、stdout を読むスレッドが自分でプロセスを一覧から取り除けた時だけ送る。`agent_stop` や全終了で止めたプロセスには送らないので、止めた側のフロントは自分で状態を更新する
- ローカルのエージェントも、接続先と同じ `target::launch_script` で起動する (「接続先」の節を参照)。sh 互換のシェル (zsh / bash など) 前提で、fish や tcsh では起動できない

### ネイティブメニュー

Tauri 標準メニューの Cmd+W は「ウィンドウを閉じる」で WebView より先に処理される。メニューを自前で構築し、アクセラレータを `menu_action` イベントでフロントに渡す。タブの操作は全てフロントが行う。

| キー | `menu_action` | 動作 |
|---|---|---|
| Cmd+T | `new_tab` | 新規タブの画面を開く |
| Cmd+Shift+T | `new_terminal_tab` | ローカルのシェルのターミナルタブを開く |
| Cmd+W | `close_tab` | タブを閉じる。タブが無ければ `hide_app` でアプリを隠す |
| Cmd+Shift+] / Cmd+Shift+[ | `next_tab` / `prev_tab` | 次 / 前のタブ |
| (なし) | `open_about` | About 画面を開く |
| (none) | `open_licenses` | Opens the Third-Party Licenses screen |

ウィンドウの閉じるボタンはアプリを隠す (`CloseRequested` を止めて `app_handle.hide()`)。

アプリのメニューの Install beckwell CLI (`install_cli`) は、フロントを通さず Rust が処理する (`cli::install_cli`)。

アプリのメニューの About Beckwell (`open_about`) は、macOS 標準のパネルではなくフロントの `AboutModal.svelte` を開く (CYBERNEURA-DEV-1460)。全デスクトップアプリ共通の書式で、`Version N.N.N` の下の行に `(YYYY-mm-dd HH:MM <タイムゾーン略称>)` のビルド日時を、**表示しているマシンのローカル時刻で**出す (リリースは GitHub Actions = UTC でビルドするので、ビルド機の時刻を埋め込まない)。標準パネルは `Version X (Y)` の 1 行しか出せない。

- `build.rs` の `emit_build_time` が `BECKWELL_BUILT_AT` (Unix 秒、UTC。`SOURCE_DATE_EPOCH` があればそれ。9999 年を超える値は無視) を埋め込む。整形済みの文字列は埋め込まない (ローカル時刻に変換できなくなる)。tauri-build は設定ファイルにしか `rerun-if-changed` を出さないので、リリースビルドだけ存在しないパスの `rerun-if-changed` で build.rs を毎回走らせる (開発ビルドは毎回の再コンパイルを避けて出さない。日時は古いことがある)
- 略称は Rust の `about::zone_abbreviation` が `localtime_r` の `tm_zone` (システムの tzdata) から取る (`JST`、`PDT`、文字の無い地域は `+04`)。**`Intl` に替えないこと**: `Intl.DateTimeFormat(undefined, { timeZoneName: 'short' })` は表示言語に依存し、英語表示の Mac (Asia/Tokyo) では `GMT+9` になる。unix 以外は None で、`built.ts` が `Intl` の名前で代える
- 年月日・時分はページが `Date` のローカルの getter で組む (`built.ts` の `builtLine`。`built.test.ts` はローカルの値で作った日時でテストする。CI は UTC)
- 値は `about_info` コマンド (`version` / `built_at` / `zone`)

### Third-party licenses

Beckwell is distributed as binaries (the macOS dmg and the Windows installer), so it ships the licenses of everything it bundles: `THIRD-PARTY-NOTICES.txt` at the repository root, shown by **Third-Party Licenses** directly below About Beckwell in the app menu (`open_licenses`; the app menu is built on Windows too). The page opens `LicensesModal.svelte`, which shows the text returned by the `third_party_notices` command (`src-tauri/src/notices.rs`: Beckwell's own `LICENSE` first, then the notices, both `include_str!`, so the app shows the text of the version it was built from). `beckwell --license` prints the same text (`notices::license_text`) and exits 0; `run()` checks for it first, before the symlink client, the GUI and standard input (`cli::license_requested` / `print_license`). The Windows release build is a GUI-subsystem program (`windows_subsystem = "windows"` in main.rs), so a console shows nothing; there, `--license` is used with a redirect (`beckwell.exe --license > licenses.txt`).

Only one of Settings / About / Third-Party Licenses is in front. About and Licenses replace each other, and opening Settings closes them (they only show text). Opening About or Licenses while Settings is open keeps Settings mounted below with its edits, and `SettingsModal`'s `suspended` prop makes it ignore keys (Esc, Tab) until the screen above closes; it then takes the focus back. Settings is not closed because it may have unsaved edits. About and Licenses share `src/lib/modal-keys.ts`: Tab / Shift+Tab cycle inside the dialog (same rule as Settings' `trapTab`), the Esc that closes them also swallows its own key repeats until the key is released (`swallowEscapeRepeat`; otherwise the held key reaches the chat tab and stops the reply), and on close the focus goes back to where it was opened from (`rememberFocus`; not when Settings is behind, which takes the focus itself).

**When you add or upgrade a dependency (npm or Cargo), move the `vendor/beckwell-ai-chat` submodule, or add a file to `static/`, run `pnpm notices` and commit `THIRD-PARTY-NOTICES.txt`.** Dependabot PRs need the same. The PR CI (macOS test job) runs `scripts/generate-third-party-notices.sh --check` and fails when the committed file differs; `src-tauri/src/notices.rs` also has tests (direct Rust dependencies at their Cargo.lock versions, listed crates and npm packages exist in the lock files, Beckwell itself is not listed).

- Needs cargo-about at the version pinned in the script (`CARGO_ABOUT_VERSION`; `cargo install cargo-about --version <it> --locked --features cli`), `node_modules`, and the submodule. The script runs `vite build` (to `build/`, same output as `pnpm build`)
- JavaScript: the packages are taken from the real client bundle. `vite.config.js` has a plugin that, only when `BECKWELL_BUNDLED_MODULES_FILE` is set, writes the IDs of the modules in the bundle; every `node_modules` package among them is listed (so bundled devDependencies such as svelte are in, and `@xterm/addon-canvas`, which nothing imports, is out). Tailwind (in the CSS), Vite's injected helpers and the chat engine submodule are added explicitly; an unknown module ID stops the script
- Rust: cargo-about, run once per distributed target (`aarch64-apple-darwin`, `x86_64-apple-darwin`, `x86_64-pc-windows-msvc`) and merged. One run over all targets lists crates that are in no binary. Beckwell itself is dropped by the workspace members of `cargo metadata`. NOTICE files of crates are appended
- Native libraries: every `*-sys` / `links` crate must be known to the script (`NATIVE`). `webview2-com-sys` statically links Microsoft's `WebView2LoaderStatic.lib` into the Windows binary; its license is in `vendor-licenses/webview2-com-sys@<version>/`
- Windows installer: what the NSIS installer from `@tauri-apps/cli` embeds (NSIS 3.08 with its LZMA module, Modern UI 2 and plug-ins, tauri-bundler's installer script, the nsis_tauri_utils DLL and the crates in it), from `vendor-licenses/tauri-cli@<version>-nsis/`. The script reads the `@tauri-apps/cli` version from pnpm-lock.yaml and stops when it changes, until what the new version embeds has been checked
- Every entry needs a non-empty license file (`LICENSE*` / `LICENCE*` / `COPYING*`; the single files of the fonts and glyph sets too); `NOTICE*` files are appended after it, and a NOTICE alone stops the script. Module IDs are compared with forward slashes, and `--check` drops a CR before the newline, so a Windows checkout gives the same result (`.gitattributes` keeps `*.sh` LF)
- Code of other projects embedded in a bundled package is found by the legal comments the minifier keeps (`/*! ... */`, `@license`). Every such comment must be in `EMBEDDED` in the script; an embedded component's license (now: RequireJS text 0.25.0 in ace-builds, the regenerator-runtime helper of @babel/helpers in DOMPurify) is appended to the package's entry from `vendor-licenses/embedded/<package>@<version>/`
- The Windows installer section also stops when `bundle.windows.webviewInstallMode` in tauri.conf.json is anything but `downloadBootstrapper` (the default): the other modes put Microsoft's WebView2 installer or runtime into the setup.exe
- License texts that packages do not ship are copied from the upstream source of that version into `vendor-licenses/<name>@<version>/` (`vendor-licenses/README.md` says where from). The directory names carry the version, so an upgrade stops the script until the text is taken again
- The font in `static/fonts/` (RobotoMono Nerd Font Mono, Nerd Fonts 3.3.0) is listed under "Other bundled assets": Roboto Mono (Apache-2.0) and the license of every Nerd Fonts glyph set, from `third-party/nerd-fonts-3.3.0/` (`SOURCES.md` there). The script reads the Nerd Fonts version from the font files and stops if it changes. Any other file in `static/` stops the script until it is listed (or added to `OWN_STATIC`)
- A GPL / LGPL / AGPL license must not be added to `accepted` in `src-tauri/about.toml` without a human decision (it changes the terms of distribution)

### コマンドライン

`beckwell [-p TEXT | -t] [-s] [--target NAME] [--mode chat|terminal] [--agent claude|codex|opencode|shell] [--title TEXT] [--summary TEXT] [--notify] [DIRECTORY]`。使い方は README と、エージェント向けのスキル `skills/beckwell/SKILL.md` にある (オプションを変えたら両方を直す)。

- `DIRECTORY` は指定した cwd でタブを開く (`--new-tab` が無くても開く。`-t` / `-p` が無ければ標準入力も読む)。ローカルの相対パスはクライアント側で絶対パスに解決してから渡す (`.` は CLI を実行したディレクトリ)。フォルダ引数はローカルだけ。リモートでは接続先の workingDirectory を使う
- 実行ファイルが symlink 経由で実行された時 (`current_exe()` の最後の要素が symlink。Install beckwell CLI が作る `/usr/local/bin/beckwell`) は、`run()` の先頭でクライアントとして動いて終わる (`cli::run_client`)。引数と config.yaml を検証し、標準入力を `--preset-message` に変え、`open -n <.app> --args ...` で起動させる。`.app` の実行ファイルをシェルから直接動かすと、GUI がターミナルにぶら下がる (閉じると SIGHUP で落ちる) ため
- 起動済みのインスタンスには、`tauri-plugin-single-instance` が 2 つ目のプロセスの引数と cwd を渡す。相対パスはその cwd から解決する。標準入力は渡らないので、クライアントが読んで引数にする。`open` は起動済みのアプリに引数を渡さず前面に出すだけなので、引数がある時は `-n` で新しいプロセスを起動させ、それが plugin 経由で引数を渡して終わる。引数が無い時は `open <.app>` だけ (起動済みなら前面に出す)
- 標準入力は、`-p` も `-t` も無く、パイプか通常のファイルの時だけ読む。ほかのプログラムから起動されると、閉じられないソケットが標準入力に付いていることがあり (Claude Code の Bash ツールで起きた)、読むと終わらない
- `-s` / `--submit` は、メッセージを入力欄に入れる代わりに送信する (cron などから作業を始めさせる用途)。チャットの画面だけで、メッセージが無ければエラー。ページは `presetMessage` (下書き) ではなく `TabInfo.submitMessage` に持ち、`ChatTab` が最初の `startSession` の後に指示の列へ積んで保留を解く (`canDispatch` が通ると列の仕組みが送る。起動できなければ列に残る)。`tabs.json` には書かない (開き直した時に二重に送らない)
- `--title` / `--summary` は、開くタブの `TabInfo.userTitle` / `userSummary` になる (どちらも固定で、LLM の名前と要約に置き換わらない)。`--target` などと同じく、タブを開かない呼び出しでは警告を出して無視する (`has_tab_spec`)。空白だけの値は Rust (`resolve_request` の `non_blank`) が指定なしにし、1 行にして上限 (名前 100 文字、要約 500 文字) で切るのはフロント (`openCliRequest` が `tab-bar.ts` の `normalizeUserTitle` / `normalizeUserSummary` を通す。名前の整形の正本がフロントにあるため)。`tabs.json` に書くので、開き直しても残る
- `--notify` は、タブを開く要求を受け取った時 (`push_request`) に Rust (`notify.rs`) が OS の通知を出す。フロントには渡さない。題は `--title`、本文は `--summary` (無ければエージェント・接続先・ディレクトリ)。メッセージの中身は出さない (通知センターに残り、ロック画面にも出るため)。要求を積んだ後に出すので、出せなくてもタブは開く (macOS は失敗を `NSLog` に残す。それ以外はプラグインが表示の失敗を捨てるので、ログにも出ない)。古い版が起動したままだと、新しい版の CLI から渡したオプションを読めずに要求ごと捨て、CLI は終了コード 0 で終わるので、アプリを更新したら起動し直してから使う。macOS は `macos/notify.m` が `UNUserNotificationCenter` を直接呼び、`willPresentNotification` でバナーを返す (コマンドラインの要求はアプリを前面に出すので、これが無いと通知が隠れる)。`tauri-plugin-notification` は macOS では非推奨の `NSUserNotification` を使い、前面でバナーを出さないので、macOS 以外だけで使う。`.app` の外 (`pnpm tauri dev`) では出ない。ad-hoc 署名の `.app` も OS に断られる (`UNErrorDomain Code=1`) ので、確かめる時は Developer ID で署名し直す (`codesign --force --options runtime -s <証明書> <.app>`)。表示されたかは `log show` の `usernoted` の `Presenting` で見られる
- 引数で渡すので、メッセージ・名前・要約は合わせて ARG_MAX (macOS は 1MB) 程度まで。超えると `open` が E2BIG で失敗する
- 受け取った側 (`cli::request_from_args`) は、要求を `CliState` に溜め、`cli_request` イベントで知らせる。フロントは `take_cli_requests` で取り出して開く (取り出すと消えるので、通知が重なっても二重に開かない)。起動時の引数も同じ経路で、フロントは初期化の時に要求があれば、起動時のタブ (`startupTab`) の代わりにそれを開く
- 接続先が `local` の時は config.yaml を読まない (設定が壊れていてもローカルは開ける。新規タブの画面と同じ)
- `--target` などを省略した時は `local` / `chat` / `claude` (startupTab や新規タブの画面の前回の選択には従わない。スクリプトから使った時に結果が変わらないように)
- 2 つ目のプロセスから要求が届いた時は、隠したアプリも出す (`app.show()` + ウィンドウの `unminimize` / `show` / `set_focus`)
- 開発中のビルド (`.app` の外) を symlink 経由で実行した時は、`open` の代わりに実行ファイルを直接起動する
- `pnpm tauri dev` は実行ファイルを直接動かすので、クライアントとしては動かない。試す時は、`target/release/bundle/macos/Beckwell.app/Contents/MacOS/beckwell` への symlink を一時ディレクトリに作って実行する

### 落ちた理由の記録 (`crash_log.rs`)

tao は `-[TaoApp sendEvent:]` と `-[TaoWindow sendEvent:]` を Rust の `extern "C"` 関数で上書きしている。その下で Rust の panic か NSException が起きて巻き戻ってくると、Rust は「panic in a function that cannot unwind」で abort する。クラッシュレポートの最上位は `tao::platform_impl::platform::app::send_event` になり、巻き戻しで下のフレームが消えるので、何が起きたかは読めない (Finder から起動したアプリの stderr は捨てられ、panic のメッセージも残らない)。release は `panic = "unwind"` (既定) なので、objc2 の `define_class!` のメソッド (`extern "C-unwind"`。muda のメニュー項目のアクション、wry の `WryWebView`) から巻き戻ってきた Rust の panic でも同じ形になる。ターミナルで文字を打ちながら Karabiner Elements で日本語入力を切り替えた時に起きたことがあり、何が投げているかはまだ分かっていない。astragal にも同じ仕組みがある

- `crash_log::install` を `run()` の先頭 (CLI のクライアントの処理の後) で呼ぶ。ログは `~/Library/Logs/Beckwell/` で、1MB を超えたら書き直す
- panic hook: メッセージ・場所・スレッド・バックトレースを `panic.log` に書いてから既定の hook を呼ぶ
- `exception_guard.m`: NSApplication と NSWindow 自身の `-sendEvent:` (tao の super 呼び出しが着く先) を `@try` 付きの実装に差し替え、受け止めた例外を `exceptions.log` と `NSLog` に書いて続ける。NSWindow も包むのは、`-[TaoWindow sendEvent:]` と、TaoApp が Cmd 付きの keyUp を `[keyWindow sendEvent:]` で直接送る経路が NSApplication の `-sendEvent:` を通らないため。受け止められないのは、tao が `extern "C"` で登録したメソッド (TaoView の `keyDown:` / `insertText:`、デリゲート) を挟んで投げられた例外 (そのフレームで abort する)。objc2 の `define_class!` のメソッド (`extern "C-unwind"`) は、release が `panic = "unwind"` なので例外が通り抜け、ここで受け止められる。`-reportException:` は `NSApplicationCrashOnExceptions` が有効だと落ちるので使わない。ログは POSIX の `open` で追記する (`NSFileManager` の `createFileAtPath:` は一時ファイルを経由して置き換えるので、置けない環境がある)
- **`objc2::exception::catch` で書き直さないこと。** 閉包を Rust のトランポリン越しに呼ぶので、`panic = "abort"` にするとそこで abort する。Objective-C で書いているのは、どちらの設定でも受け止められるようにするため (astragal は `panic = "abort"`)
- `.m` は build.rs が macOS ターゲットの時だけ cc でビルドする。例外を受け止めることは Rust のテストでは確かめられない (イベントを流す NSApplication が要る)。確かめる時は、`.m` と一緒に clang でビルドした小さなプログラムで `[NSApp sendEvent:(NSEvent *)[NSObject new]]` と `[window sendEvent:...]` を呼ぶ (unrecognized selector の例外になる)。guard が無ければプロセスが終わり、あれば続いてログに 1 件ずつ残る

### Windows

macOS と同じソースから Windows (x64) 版を作る。OS で分かれる所は `cfg(unix)` / `cfg(windows)` / `cfg(target_os = "macos")` で囲ってあり、macOS の経路は変えていない。利用者向けの違いは README の「Windows での違い」。

- **手元のプログラムはシェルを挟まずに起動する** (`target.rs` の Windows 用の `pipe_command_with` / `pty_command`)。Explorer から起動したアプリは利用者の PATH を引き継ぐので、macOS のような対話ログインシェル (`launch_script`) は要らず、sh があるとも限らない。接続先の側で動かす sh スクリプトは Unix と同じものを `ssh` / `kubectl` の引数で渡す
- `CreateProcess` は PATH から `.exe` しか探さないので、`windows::resolve_program` が `.exe` / `.cmd` / `.bat` / `.com` を補って探す (npm が入れる `codex.cmd` など。PATH の後に、Claude Code のネイティブ版が入る `~/.local/bin` も見る)。`.cmd` は Rust の `Command` が `cmd.exe /c` で起動する
- **`sh` は Git for Windows のもの** (`resolve_program("sh")`。PATH に無ければ `CLAUDE_CODE_GIT_BASH_PATH`、`git.exe` の場所、既定のインストール先から `<Git>\bin\sh.exe` を探す。`usr\bin\sh.exe` ではなく `bin\sh.exe` なのは、こちらが `usr\bin` を PATH に足してから起動するため)。ローカルの記録を読む `claude_sessions` / `claude_transfer` のスクリプトがこれで動く。Claude Code は記録のディレクトリ名を Windows のパス (`C:\Users\...` → `C--Users-...`) から作るので、`PROJECT_DIRECTORY` は Windows のビルドでだけ `pwd -W` を先に試す (sh の `pwd -P` は `/c/Users/...` を返す。Unix の接続先では `-W` が失敗して `pwd -P` に戻る)
- **作業ディレクトリに置かれたプログラムを起動しない。** cmd.exe は名前だけのコマンドを PATH より先に作業ディレクトリ (利用者が開いたプロジェクト) から探すので、`.cmd` のシムが呼ぶ `node` などをそこから拾う。手元の `Command` と PTY のコマンドに `NoDefaultCurrentDirectoryInExePath=1` を付け、`resolve_program` は PATH の相対の項目 (`.` や空) を飛ばす。`target.rs` の `cmd_shim_does_not_run_a_program_planted_in_the_working_directory` が、守りが無いと偽物が動くことまで確かめている
- GUI アプリからコンソールのプログラムを起動するとコンソールのウィンドウが開くので、`Command` には `target::hide_console` (`CREATE_NO_WINDOW`) を付ける。`Command` を新しく足す時も付ける
- **終了は `taskkill /T /F`** (`windows::kill_process_tree`)。SIGTERM に当たるものが無く、`.cmd` 経由のエージェントは `cmd.exe` の子なので、子孫ごと止める。実行中のツールのコマンドも一緒に止まる
- ターミナルタブは ConPTY (portable-pty) で PowerShell を起動する。最初の入力は CR で確定し、sh の構文の `cd -- "$BECKWELL_CWD" &&` は送らない (cwd は起動時に渡す)
- `canonicalize` は `\\?\C:\...` を返す。ほかのプログラムに渡すパスは `target::plain_path` で外す (cmd.exe が作業ディレクトリとして断り、Claude Code は記録のディレクトリを別の名前にする)
- `AppHandle::hide` は macOS だけ。それ以外は `hide_application` がウィンドウを最小化する (隠すと戻り口が無い。トレイアイコンは無い)
- メニューのアクセラレータは `build_menu` で分ける (Ctrl+T / Ctrl+W はシェルの readline が使うので Shift を足す)。Services / Hide / Install beckwell CLI は macOS だけ
- `tauri-plugin-single-instance` は Windows では引数を `|` でつないで渡すので、`|` を含むメッセージ・`--title`・`--summary` は分かれて届く (`|` の後ろが別のオプションとして読まれる) (astragal は base64 で包んで起動し直している。Beckwell は未対応)
- sh や Unix のファイル (symlink・FIFO・権限) に依るテストは `cfg(unix)` で外してある (`persistent_session` / `claude_sandbox` / `claude_transfer` / `claude_sessions` はモジュールごと)。Windows だけのテストは `target.rs` と `claude_sessions.rs` の `cfg(windows)`
- **実機で確かめたのは、Windows 11 でのテスト・インストーラーのビルド・インストール・起動と、チャットタブのエージェントの起動まで。** 画面の表示と操作、ターミナルタブ、リモートの接続先 (ssh / kubectl)、永続セッション、Move…、タブ名と要約は未確認

### 起動時の白フラッシュ

macOS の WKWebView は初回描画まで白く、wry は `backgroundColor` を WebView に適用する処理が iOS 専用。ウィンドウは `visible: false` で作り、フロントが初回描画後 (2 フレーム後) に `show()` する。Rust 側に 3 秒後のフォールバックあり。`app.html` の背景色はインライン style (CSS 読み込み前から暗くする)。

### フォント

- RobotoMono Nerd Font Mono を `static/fonts/` に置き、`app.css` の `@font-face` で明示的に読み込む。WKWebView はシステムフォントを自動では拾わない
- Its licenses (Roboto Mono and the Nerd Fonts glyph sets) are in THIRD-PARTY-NOTICES.txt. If you replace the font, take the license files of the new Nerd Fonts version into `third-party/` (see "Third-party licenses")
- Terminal の `lineHeight` (1.2) と `fontFamily` は CSS 側と揃える

### リンク

`@xterm/addon-web-links` と `linkHandler` (OSC 8) の両方で、Cmd / Ctrl 押下時だけ `@tauri-apps/plugin-opener` の `openUrl` で開く。

### 起動時のタブ

`config.yaml` の `startupTab` (`target` / `mode` / `agent`) で、起動時に開くタブを選べる。無ければローカルの Claude のチャット。`targets` に無い接続先はローカルに、その接続先で使えないエージェントは使えるものに寄せる。実機確認では、新規タブの画面をキーで操作しなくても目的のタブを開けるので、これを使うとよい。

### Command+Q asks before quitting (macOS, `src-tauri/src/quit.rs`)

An NSEvent local key monitor (installed in `setup`) catches Command+Q before the menu and shows a sheet on the main
window (the app is brought back first if it was hidden). Quit, or a second Command+Q sent to the main window or its
sheet while the sheet is still up, quits; a held-down key does not answer. The app menu's Quit is a plain item without
the shortcut (`quit::menu_item`, id `app_menu_quit`), so a Command+Q the monitor misses does nothing instead of
quitting without asking. Ported from cyberneura/dagscape by way of cyberneura/astragal; keep them in step.

## OpenCode の検証環境

`docker/agent-test/` に、opencode を入れて sshd を動かすコンテナがある。Beckwell には SSH の接続先として登録し、リモートの経路ごと確かめる。

```bash
docker/agent-test/up.sh     # ビルドと起動。1Password の op://development/beckwell-agent-test/.env をコンテナの ~/.agent-env に流し込む
docker/agent-test/down.sh   # 止める (キーはコンテナごと消える)
```

- `up.sh` は鍵 (`~id_ed25519`) と `~ssh_config` (Host `beckwell-agent-test`、127.0.0.1:2222) を作る。どちらも `~` で始まるので gitignore される。Beckwell の ssh は `-F` を受けないので、`~/.ssh/config` に `Include <このディレクトリ>/~ssh_config` を足してから、`config.yaml` の接続先に `ssh: beckwell-agent-test` と `workingDirectory: /workspace` を書く
- キーはホストのディスクに書かず、`op read` の出力をパイプでコンテナに渡す。コンテナのログインシェル (`~/.profile`) が `set -a` で読む
- OpenCode は、キーが無くても無料の `opencode/*` モデルで動く

## 既知の制限

- タブを閉じる時の確認は、チャットタブの入力欄に書きかけの文字がある時だけ (「下書きを失わない」の節)。ターミナルタブの入力エリアの下書きと、チャットタブの送っていない指示の列は、確認なしで閉じる (下書きの記録にも入らない)
- SIGHUP を無視して端末を握るプロセス (nohup 等) は残り、その場合 PTY の読み書きスレッドが残る
- ローカルの Shell のターミナルタブを開くたびに `startupCommand` が実行される
- チャットタブの OpenCode は、プラン (`plan` の更新)、モードの切り替え、エージェントのファイル・端末の要求 (`fs/*` / `terminal/*`) に未対応
- チャットタブの Codex は、スラッシュコマンド (`/resume` 以外) と、モデルの選択と、コマンド・ファイル変更以外の要求 (権限の追加、利用者への質問、MCP の入力要求) に未対応
- macOS の接続先に ssh でチャットを開くと、claude が `Not logged in` になることがある。認証情報が Keychain にあり、ssh のセッションからは読めないため (ターミナルタブで `security unlock-keychain` してから claude を使うことはできる)
- チャットタブの Restart は、前のプロセスの終了を待たずに次を起動する (SIGTERM は送信済み)
- 手元の `$SHELL` が sh 互換 (zsh / bash など) でないと、チャットタブとリモートのターミナルタブを起動できない (`claude` / `codex` / `ssh` / `kubectl` を、sh の構文を使うスクリプトで `$SHELL` 経由で起動するため)。ローカルのターミナルタブは `$SHELL -l -i` を直接起動するので動く。リモートのログインシェルも sh 互換が前提
- チャットタブのコードブロックに、構文の色付けは無い
- ストリーミング中の応答のコードブロックでコピーすると、次の描画 (100ms ごと) でボタンが作り直され、チェックマークが 3 秒より早く消える (コピー自体はできている)
- チャットタブで続きから始めた Claude のセッションが、巻き戻して別の続きを書いたもの (記録の中で会話が枝分かれしている) だと、捨てた側の枝の会話も画面に出る (記録を書かれた順に並べていて、`parentUuid` をたどっていない)。エージェントの側の文脈は正しい
- チャットタブで続きから始めたセッションは、長い会話の古い部分と、巨大な行 (画像を貼ったメッセージ、長いツールの結果) が画面に出ない。エージェントの側の文脈には残っている
- Claude の過去のセッションの一覧は、作業ディレクトリのパスに ASCII 以外の文字があると出ないことがある (記録のディレクトリ名を sh で組み立てていて、Claude Code の名前の付け方と文字の数え方が違う)
- 過去のセッションの絞り込みは、一覧に読み込んだもの (Claude は新しい 200 件、Codex は 100 件) の題と ID だけを見る。それより古いセッションは UUID を貼っても出ず、会話の中身では探せない
- 永続セッションは ssh の接続先の Claude だけ。`out.jsonl` は終わらせるまで消さないので、長いセッションほど大きくなり、繋ぎ直す時の再生に時間がかかる。同じセッションに 2 つのタブから同時には繋げない (後から繋いだ方が勝つ)
- 永続セッションで、送っている途中で回線が切れた行は claude に届かない (利用者が送り直す)
- 添付した画像の一時ファイルは消さない。リモートの接続先には画像を添付できない
- リモートの接続先の Codex で応答を中止した時、実行中だったコマンドが残ることがある (起動し直しで止まるのは手元の `ssh` / `kubectl` で、相手の codex がコマンドを終わらせるかは確かめていない)
- ターミナルタブごとに WebGL コンテキストを使うので、16 枚程度を超えると古いタブの描画が消えることがある
- タブの復元は、終了の直前 1 秒ほどの変化を取りこぼすことがある。ターミナルタブの中身と、サブターミナルの幅は戻らない。Claude / Codex を起動するターミナルタブは新しい対話セッションになる

- Windows 版の制限は README の「Windows での違い」を参照 (sandbox、op-bridge、シェルの現在のディレクトリの取得、`|` を含むコマンドラインのメッセージ)

## 参考プロジェクト

- secondary-terminal (`~/workspace/secondary-terminal`): VSCode 拡張のターミナル。xterm.js の設定の参考
- textpad (`~/workspace/textpad`): ACE エディタの使い方、config.yaml の読み込みの参考
