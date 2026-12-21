# Beckwell

Claude Code などの CLI エージェントを使いやすくするための Tauri アプリケーションです。

名前は "at one's beck and call" (呼べばすぐ来る) から取っています。

## 概要

このアプリは、Claude Desktop のような使い勝手を目指し、Claude Code などの CLI エージェントとのチャットを快適に行えるようにするためのアプリケーションです。ウィンドウは 1 つで、タブごとに「チャット」か「ターミナル」を選べます。

## 特徴

- **チャットタブ**: ターミナルを介さず、Claude Code・Codex・OpenCode と JSON でやりとりするチャット画面
- **ターミナルタブ**: xterm.js (WebGL レンダリング、NerdFont 対応) のターミナルと、ACE エディタの入力エリア。Command + Enter で入力内容をターミナルに送信
- **複数タブ**: チャットとターミナルを同じタブバーに並べて使える
- **リモートの接続先**: SSH のサーバーや Kubernetes の deployment の中で、チャットやターミナルを開ける
- **永続セッション**: SSH の接続先の Claude を、回線が切れてもタブを閉じても動かし続け、後から繋ぎ直して続けられる
- **Cmd + クリックでリンクを開く**: ターミナル上の URL を既定のブラウザで開く
- **ダークテーマ**: 起動時の白フラッシュなし
- **Tailwind CSS 4 によるモダンな UI**
- **シングルインスタンス**: 複数起動を防止し、既存のウィンドウを前面に表示
- **コマンドライン**: `beckwell -p "メッセージ"` で、入力欄にメッセージを入れたタブを開く。`--submit` を付けると、そのまま送信して作業を始めさせる (cron など)。`--title` / `--summary` でタブの名前と要約を指定でき、`--notify` で OS の通知も出せる
- **動的なリサイズ対応**: ResizeObserver によるターミナルサイズの自動調整

## 対応 OS

macOS (Intel / Apple Silicon) と Windows (x64) で動きます。Windows 版は署名していない NSIS インストーラー (`Beckwell_<version>_x64-setup.exe`) で、利用者ごと (`%LOCALAPPDATA%\Beckwell`) に入ります。

### Windows での違い

- **エージェントの起動**: チャットタブの `claude` / `codex` / `opencode` と、リモートの接続先に使う `ssh` / `kubectl` は、PATH (と `%USERPROFILE%\.local\bin`) から直接起動します (`.exe` と、npm が入れる `.cmd`)。ログインシェルは経由しません。Claude Desktop に同梱の Claude Code は PATH に無いので、Claude Code を別に入れてください
- **Git for Windows が要る機能**: ローカルの Claude の過去のセッションの一覧と続き、Move… は、Git for Windows の `sh` で記録を読みます (PATH か、既定のインストール先から探します)
- **ターミナルタブ**: ローカルのシェルは PowerShell 7 (`pwsh`)、無ければ Windows PowerShell です。`startupCommand` はそのシェルに入力されます
- **キー**: New Tab は Ctrl+Shift+T、New Terminal Tab は Ctrl+Shift+N、Close Tab は Ctrl+Shift+W です (Ctrl+T / Ctrl+W はシェルが使います)。そのほかは macOS の Cmd を Ctrl に読み替えます
- **ウィンドウの閉じるボタン**: アプリを隠す代わりに最小化します。終了はメニューの Beckwell → Quit です
- **設定ファイル**: `%USERPROFILE%\.config\beckwell\config.yaml`
- **コマンドライン**: Install beckwell CLI はありません。`beckwell.exe` に同じ引数を直接渡します。標準入力は読みません。`|` を含むメッセージ・タブの名前・要約は渡せません (起動済みのアプリへ引数を渡す時に `|` で区切られます)

Windows では使えないもの:

- Claude の sandbox の表示と切り替え (Claude Code の sandbox が Windows に無い)。タブ名と要約の `claude-code` provider も、sandbox を必須にして起動するので使えません (未確認)。`fm` provider は macOS だけです
- op-bridge の逆トンネル (`opBridge` は無視されます)
- サブターミナルを「シェルが今いるディレクトリ」で開くこと (タブを開いた時のディレクトリで開きます)。タブの復元も、シェルの中で `cd` した先ではなく開いた時のディレクトリに戻ります
- Objective-C の例外の記録 (`exceptions.log`)

## 技術スタック

### フロントエンド
- **SvelteKit 5**: フロントエンドフレームワーク
- **Tailwind CSS 4**: スタイリング
- **xterm.js 5.5.0**: ターミナルエミュレーター
  - WebGL Addon: 高速レンダリング
  - Unicode11 Addon: Unicode 11 サポート
  - Web Links Addon: URL の検出
- **ACE Editor**: コードエディタ
  - Markdown モード
  - Monokai テーマ
  - VSCode キーバインド

### バックエンド
- **Tauri 2.0**: デスクトップアプリフレームワーク
- **Rust**: シェルバックエンドの実装
- **portable-pty**: PTY (pseudo-terminal) の実装

## 開発環境のセットアップ

### 必要な環境
- Node.js (v22.12 以降)
- Rust (最新版)
- RobotoMono Nerd Font (フォントファイルが static/fonts/ に含まれています)

### インストール

```bash
# チャットのエンジン (git submodule の vendor/beckwell-ai-chat) の取得
git submodule update --init

# 依存関係のインストール
pnpm install

# 開発サーバーの起動
pnpm tauri dev
```

### ビルド

```bash
# プロダクションビルド
pnpm tauri build

# Windows のインストーラー (src-tauri/target/release/bundle/nsis/ にできる)
pnpm tauri build --bundles nsis
```

手元で常用する `.app` は、`pnpm local-deploy` でビルド・署名・Apple 公証・staple を行って `/Applications` に置きます (Developer ID の証明書が必要です)。置き場所が変わるので、メニューの Install beckwell CLI をやり直してください。

### テスト

```bash
pnpm test                    # フロントエンドのユニットテスト (vitest)
cd src-tauri && cargo test   # Rust のユニットテスト
```

### リリース

`src-tauri/tauri.conf.json` の `version` を上げて main に載せると、GitHub Actions (`.github/workflows/release.yml`) が macOS の universal `.dmg` (Developer ID で署名・公証。`.app` と `.dmg` の両方) と Windows の NSIS インストーラー (`.exe`、署名なし) をビルドして GitHub Release に公開します。テスト (svelte-check / vitest / cargo test) は macOS と Windows の両方で走ります。`package.json` と `src-tauri/Cargo.toml` の `version` も同じ値にそろえてください。version を変えない push では何も起きません。

リポジトリの Secrets に次の 6 つが必要です。1 つでも欠けていると、リリースは draft を作る前に失敗します。登録した後は Actions の Release ワークフローを `Run workflow` (workflow_dispatch) で再実行してください。

| Secret | 内容 |
|---|---|
| `APPLE_CERTIFICATE` | Developer ID Application 証明書 (秘密鍵込み) を書き出した `.p12` を base64 にしたもの |
| `APPLE_CERTIFICATE_PASSWORD` | `.p12` を書き出した時のパスワード |
| `APPLE_SIGNING_IDENTITY` | 署名に使う identity (例: `Developer ID Application: Cyberneura K.K. (2YN5TLNQ9J)`) |
| `APPLE_ID` | 公証に使う Apple ID のメールアドレス |
| `APPLE_PASSWORD` | その Apple ID の App 用パスワード (appleid.apple.com で発行) |
| `APPLE_TEAM_ID` | Team ID (例: `2YN5TLNQ9J`) |

## プロジェクト構造

```
beckwell/
├── src/                      # フロントエンドのソースコード
│   ├── routes/              # SvelteKit のルート
│   │   ├── +page.svelte    # メインページ (タブ・ターミナル用の入力エリア)
│   │   └── +layout.svelte  # レイアウト
│   ├── lib/
│   │   ├── ChatTab.svelte       # チャットタブ 1 つぶんの画面
│   │   ├── chat/                # エージェントごとの通信の解釈 (Claude / Codex)、Markdown の表示
│   │   ├── NewTab.svelte        # 新規タブの画面
│   │   ├── tab-spec.ts          # 新規タブで選ぶ内容
│   │   ├── terminal-session.ts  # ターミナルタブ 1 つぶんの xterm
│   │   ├── SideTerminal.svelte  # チャットタブの横に開くターミナル
│   │   ├── side-terminal.ts     # その区画のウィンドウの広げ方と幅の計算
│   │   └── show-window.ts       # 初回描画後のウィンドウ表示
│   └── app.css             # グローバルスタイル
├── src-tauri/               # Tauri (Rust) のソースコード
│   ├── src/
│   │   ├── lib.rs          # PTY セッション管理・メニュー・設定
│   │   ├── cli.rs          # コマンドラインの引数の解釈と、CLI のインストール
│   │   ├── crash_log.rs    # 落ちた理由の記録 (panic と Objective-C の例外)
│   │   ├── agent_process.rs  # チャットタブのエージェントの子プロセス管理
│   │   ├── claude_sessions.rs  # Claude Code の過去のセッションの記録の読み出し
│   │   ├── claude_transfer.rs  # Claude Code のセッションの記録を別の接続先へ移す
│   │   ├── claude_sandbox.rs   # Claude Code の sandbox の設定の読み書き
│   │   ├── persistent_session.rs  # 接続先で切り離して動かす永続セッションの中継
│   │   └── target.rs         # 接続先 (SSH / Kubernetes) のコマンドの組み立て
│   ├── Cargo.toml          # Rust の依存関係
│   └── tauri.conf.json     # Tauri の設定
├── static/                  # 静的ファイル
│   └── fonts/              # フォントファイル
├── skills/beckwell/         # コマンドラインの使い方を AI エージェントに教えるスキル
└── package.json            # Node.js の依存関係
```

## 使い方

アプリを起動すると、前回の終了時に開いていたタブを開き直します (「タブの復元」の節)。開いていたタブが無ければ、ローカルの Claude のチャットタブが 1 つ開きます (設定の `startupTab` で変えられます)。

### 新規タブ

⌘T (またはタブバー右端の `+`) で、何を開くかを選ぶ画面が出ます。

| 項目 | 選択肢 |
|---|---|
| Target | `local` と、設定ファイルの `targets` に書いた接続先 |
| Mode | Chat (チャット) / Terminal (ターミナル) |
| Agent | Claude / Codex / OpenCode / Shell (Shell は Terminal のみ) |
| Session | Normal / Persistent (Persistent は SSH の接続先の Chat の Claude のみ。下記) |

↑↓ で項目、←→ で選択肢を選び、Enter で開きます。前回の選択が初期値になります。

タブバー右端の `>_` (⌘⇧T) は、ローカルのシェルのターミナルタブをすぐに開きます。

### タブ

| キー | 動作 |
|---|---|
| ⌘T | 新規タブ (選ぶ画面) |
| ⌘⇧T | 新規ターミナルタブ (ローカルのシェル) |
| ⌘W | タブを閉じる (タブが無い時はアプリを隠す)。チャットタブの入力欄に書きかけの文字がある時は、閉じる前に確認します |
| ⌘⇧] / ⌘⇧[ | 次 / 前のタブ |
| ⌘1〜8 | N 番目のタブ |
| ⌘9 | 最後のタブ |

最後のタブを閉じてもアプリは終了せず、タブが無い画面になります。終了は ⌘Q です。

タブはドラッグして、別のタブの前後へ並べ替えられます (離した位置のタブの左半分なら前、右半分なら後ろ)。ドラッグ中に Esc を押すと取り消します。番号 (⌘1〜9) と、次の起動で開き直す順も並びに従います。

### 書きかけのメッセージ

チャットタブの入力欄に書いて、まだ送っていない文字は、次のように残ります。

- 書きかけの文字があるチャットタブを ⌘W かタブの × で閉じようとすると、確認が出ます (Esc か Cancel で戻ります)
- 閉じた場合も、その文字は接続先ごとに残り、同じ接続先で次に開いたチャットタブ (新規タブの画面から開いたもの、起動時のタブ) の入力欄に戻ります。接続先ごとに新しい 30 件までです
- 開いているタブの書きかけの文字は、変わるたびに記録されます。アプリが不意に終了しても、次の起動で、開き直したタブか、同じ接続先で最初に開いたチャットタブに戻ります (`restoreTabs: false` でも戻ります)

記録はアプリの WebView の保存領域 (localStorage) に、設定ファイルごとに分けて平文で置かれます。保存できなかった時は、閉じる前の確認がそのことを知らせます。ターミナルタブの入力エリアは対象外です (開いているタブの下書きは「タブの復元」で戻ります)。

### タブの復元

開いているタブの状態は、変わるたびに `~/.config/beckwell/tabs.json` (設定ファイルと同じディレクトリ) に書かれ、次の起動で開き直されます。

| タブ | 戻るもの |
|---|---|
| チャット | 接続先、エージェント、`cwd` 欄、会話の続き (Claude は `--resume`、Codex は `thread/resume`。永続セッションは繋ぎ直し)、モデル、入力欄の下書き |
| ターミナル | 接続先、起動するもの、作業ディレクトリ (ローカルはシェルで `cd` した先)、入力エリアの下書き |
| 共通 | タブの並び、前面のタブ、LLM が付けたタブ名と要約、サブターミナルを開いていたこと (その作業ディレクトリ) |

ターミナルタブは新しいシェルを開くだけで、画面の出力や動いていたプログラムは戻りません (Claude / Codex を起動するターミナルタブは、新しい対話セッションになります)。チャットタブの会話の続きは、そのセッションの記録が残っている時だけです (何も送っていないセッションは、新しいセッションとして開きます。記録が消されていた時は起動に失敗した注記が出るので、Start で新しいセッションを始めてください)。設定から消えた接続先のタブは開きません。終了の直前 1 秒ほどの変化 (打ちかけの下書きなど) は失われることがあります。

設定の `restoreTabs: false` で無効にできます (常に `startupTab` を開き、`tabs.json` も書きません)。設定ファイルを読めない時は、接続先が消えたのか分からないので、保存したタブをそのまま開きます。リモートのタブは起動に失敗しますが (チャットタブは注記が出て、ターミナルタブは閉じます)、保存したタブにリモートのものがある間は `tabs.json` を書かないので、設定を直して起動し直せば元のタブが戻ります。

設定の `tabSummary` を有効にすると、タブの中身から LLM がタブ名 (全角 10 / 半角 20 文字まで。開いている他のタブと重ならない名前) と 1〜2 文の要約を付けます。要約はタブにマウスを乗せた時の説明か、タブバーの下の欄 (3 行まで。収まらない分は省略記号) に出ます (「タブ名と要約」の節)。

### チャットタブ

Claude Code (`claude` コマンドの stream-json モード) か Codex (`codex app-server`) を起動し、応答・思考・ツール実行をブロックごとに表示します。

- 上部の `cwd` 欄で作業ディレクトリ、セレクトでモデルを指定し (Claude のみ。Codex は `~/.codex/config.toml` の設定に従います)、Start / Restart でセッションを開始し直します。Claude のモデルは、起動中に選び直すとその場で切り替わります
- 入力欄の行頭で `/` を打つと、スラッシュコマンド (スキルを含む) の候補が出ます (Claude)。`/model sonnet`・`/compact`・`/context`・`/usage`・`/clear` などは、そのまま送れば Claude Code が処理します。`/resume` はチャットタブが処理し、過去のセッションの一覧を出します (Codex でも使えます)
- Claude Code の対話画面だけのコマンドのうち、次のものはチャットタブが代わりに行います (Claude)。応答の途中でも送れます
  - `/remote-control [名前]` (`/rc`): Remote Control を始め、claude.ai でこのセッションを続ける URL を出します。繋いでいる間は上部に `RC` が出て、クリックするとその URL を開きます。`/rc off` で切ります
  - `/sandbox`: sandbox の設定 (有効か、読み書きできない場所、通信できるドメイン) を出します。ローカルでは `/sandbox on` / `/sandbox off` で切り替え、同じセッションの続きとして起動し直します (上部の `Sandbox` と同じ。応答の途中は切り替えません)
  - `/status`: バージョン・セッション・アカウント・モデル・MCP サーバー
  - `/permissions`: 権限のルールの一覧 (表示だけ。変えるのは設定ファイルで)
  - `/plan`: plan モードにします (上部に `Plan` が出ます)。`/plan off` で前のモードに戻します
- 下部の入力欄に書いて ⌘Enter (または Send) で送信します
- 開いた直後は、その作業ディレクトリの過去のセッションの一覧が出ます。選ぶと、それまでの会話を表示して続きから始めます (ターミナルの `claude` / `codex` で作ったセッションも選べます)。選ばずにメッセージを送れば新しいセッションになり、一覧は消えます
- `tabSummary` が有効な時にチャットタブで付いたタブ名と要約は、セッションごとに覚えておき、一覧では題の代わりにタブ名を、その下に要約を出します (「タブ名と要約」の節)
- 一覧の見出しの入力欄に打つと、題 (覚えておいたタブ名と要約を含む) かセッション ID (先頭から。UUID を丸ごと貼ってもよい) で絞り込めます。空白で区切ると、全ての語を含むものだけが残ります。↑ / ↓ で選び、Enter で続きを始めます。一覧に出るのは新しい 200 件 (Codex は 100 件) です。入力欄から `/resume` を送って出した時は、すぐ絞り込めるよう絞り込みの欄にフォーカスが移ります
- 自分のメッセージとエージェントの応答は Markdown として表示します (見出し・リスト・コードブロック・表など)。`http(s)` のリンクはクリックするとブラウザで、`mailto` のリンクはメールアプリで開きます (それ以外のリンクは開きません)。画像は読み込まず、リンクとして表示します
- ツールの実行に許可が必要な時は、Allow / Deny のボタンが表示されます
- Claude が選択肢を示して尋ねてきた時 (AskUserQuestion) は、質問と選択肢が表示されます。選択肢を押すか自由記述欄に書いて Submit を押すと答えが送られます。1 つだけ選ぶ質問で、自由記述欄に書いた後に選択肢を押すと、書いた文字は薄く表示されて残り、送られるのは選択肢です。自由記述欄を押すと、その文字を答えに戻せます。Decline で答えずに断れます
- 入力欄に画像をペーストするか、画像ファイル (png / jpg / jpeg / gif / webp) をウィンドウにドロップすると、画像を一時フォルダに置いて `[@/そのパス]` を入力欄のカーソル位置に挿入します (画像以外のファイルをドロップした時は、そのパスを挿入します)。エージェントはそのパスを読んで画像を見ます。リモートの接続先では手元のファイルを相手が読めないので、画像は添付されません (ドロップしたパスはそのまま挿入されます)。一時フォルダの画像は自動では消しません
- ⌘F で会話の中を検索できます。Enter / ⇧Enter (または ⌘G / ⌘⇧G) で次 / 前の一致へ移り、Esc で閉じます。閉じているツールの入出力の中は検索しません
- 応答の途中は Send ボタンが Stop に変わり、押すか Esc で応答を中止できます (検索バーが開いている時の Esc は、検索を閉じます)。実行中のコマンドも止まり (リモートの接続先の Codex を除く)、そのまま続けてメッセージを送れます
- 応答の途中でも、入力欄に書いて ⌘Enter (または Queue) を押すと、その指示は列に積まれ、エージェントが待機状態になるたびに古いものから 1 つずつ送られます。列は入力欄の上に出て、送られるまで書き換えられます。`↑+` で 1 つ上の指示に連結し (1 回の指示にまとめます)、✕ で取り除きます。Stop や Restart の後は、溜まっている指示を自動では送らず (列に `held` と出ます)、Resume を押すか、入力欄から直接送ると再開します
- ローカルの Claude では、上部に Claude Code の sandbox の状態 (`Sandbox` / `No Sandbox`) が出ます。`Sandbox` をクリックすると、その作業ディレクトリの sandbox を無効にし、同じセッションの続きとして起動し直します。書き換えるのは、Git のリポジトリのルート (リポジトリの外では作業ディレクトリ) の `.claude/settings.local.json` の `sandbox.enabled` です (Claude Code の `/sandbox` と同じ場所)。同じリポジトリの他のセッションの sandbox も無効になります。このファイルが無ければ作るので、Git で管理しないようにしてください。有効に戻すのは `/sandbox on` です
- ローカルの Claude では、Claude in Chrome (Chrome 拡張) が使えます (`--chrome` を付けて起動します)。リモートの接続先では、相手から手元の Chrome に繋げないので使えません
- Claude のセッションは、Move… で別の接続先 (または同じ接続先の別のディレクトリ) へ移して続けられます (下記)
- 上部のターミナルのアイコンを押すと、チャットの右にサブターミナルが開きます (下記「サブターミナル」)
- タブを閉じるとセッションは終了します (永続セッションを除く。下記)

リモートの接続先では、相手のサーバーに `claude` / `codex` コマンドが入っていて、ログイン済みである必要があります。macOS の接続先に ssh で繋ぐと、認証情報 (Keychain) を読めずに `Not logged in` になることがあります。

ローカルでは、`claude` / `codex` コマンドがログインシェル (`$SHELL`) の PATH から見つかる必要があります (`.zshrc` などの対話シェル用の設定で通した PATH も使われます)。

手元の `$SHELL` と、リモートの接続先のログインシェルは、sh 互換 (zsh / bash など) を前提にしています。fish や tcsh では、チャットタブとリモートのターミナルタブを起動できません (ローカルのターミナルタブは使えます)。

#### セッションを別の接続先へ移す (Claude)

ノート PC で進めていた会話を、夜はサーバーで続ける、といった使い方のための機能です。逆向き (サーバー → 手元) も同じ操作です。

1. 移す元で、作業中の変更をコミットして push しておきます (Beckwell はソースコードを移しません)
2. 移す先に同じリポジトリを clone し、同じブランチを pull しておきます
3. チャットタブの上部の Move… を押し、移す先の接続先と、clone したディレクトリ (空なら接続先の `workingDirectory`) を選んで Move を押します

Claude Code が残したセッションの記録 (`~/.claude/projects/<ディレクトリ>/<セッション ID>.jsonl`) を移す先の同じ場所へ写し、そのタブを移す先で続きから始めるタブに入れ替えます。移す元の記録は消しません。移す先に同じセッションの記録が既にあれば (行って戻ってきた時)、上書きする前に `.jsonl.bak` に残します。

移した後の会話には、両側の git の状態を比べた結果が出ます。未コミットの変更・push していないコミット・HEAD の違いがあれば赤字で知らせるので、揃えてから続けてください。入力欄には「別の場所から移してきたので、それまでの会話のパスは古い場所のもの」という下書きが入るので、そのまま送るとエージェントが混乱しにくくなります。移す前に書きかけていた文と、まだ送っていない列の指示も、その下に入ります。

移すのは会話の記録だけです。サブエージェントの記録など、セッションのディレクトリ (`<セッション ID>/`) の中身は移しません。

#### 永続セッション (SSH の接続先の Claude)

新規タブの画面で Session に Persistent を選ぶと、接続先で claude を ssh のセッションから切り離して起動します。回線が切れても、タブを閉じても、アプリを終了しても、claude は接続先で動き続けます。

- 回線が切れると、タブに Reconnect が出ます。押すと、それまでの出力を再生して画面を作り直し、続きから使えます。切れている間に届いた権限確認や質問には、繋ぎ直してから答えられます (claude はそれまで待っています)
- 同じ接続先に Persistent のタブを開くと、会話を始める前の画面に、動いているほかの永続セッションの一覧が出ます。選ぶとそのセッションに繋ぎます (閉じたタブの続きや、別の Mac から始めたセッション)。✕ で終わらせられます
- 1 つのセッションに後から別のタブが繋ぐと、先に繋いでいたタブは切れます
- 送っている途中で回線が切れたメッセージは、claude に届きません (繋ぎ直してから送り直してください)
- 終わらせるのは End、一覧の ✕、繋いでいる間の Restart です。一覧から別のセッションを選んだ時や、/resume で過去の会話を選んだ時は、それまでのセッションを、使われていれば接続先に残し (一覧から繋ぎ直せます)、誰も使っていなければ終わらせます。タブを閉じた時は、そのタブで新しく始めてまだ誰も何も送っていないセッションだけを終わらせます。終わらせられなかった時は、新しく始めずにそのセッションを残します。永続セッションがある間は、cwd 欄で Enter を押しても起動し直しません
- 接続先の `~/.beckwell/sessions/<ID>/` に、claude の出力と送った内容を残します (セッションを終わらせると消します)。長いセッションほど大きくなり、繋ぎ直す時の再生にも時間がかかります
- 接続先には sh 互換のログインシェルと、`mkfifo` / `tail` / `awk` が要ります。`systemd-logind` が `KillUserProcesses=yes` の Linux では、ログアウトで claude も止まります

### ターミナルタブ

1. 上部にターミナル、下部に入力エリアが表示されます
2. 入力エリアにテキストを入力し、Command + Enter (macOS) または Ctrl + Enter (Windows/Linux) で送信します
3. 送信内容はターミナルに送られ、入力エリアはクリアされます
4. ターミナル上の URL は Cmd + クリックでブラウザで開きます

Agent に Claude / Codex を選ぶと、そのコマンドを実行します (リモートでは、終了するとシェルに戻ります)。Shell を選ぶと素のシェルのままで、ローカルでは `startupCommand` を実行します。リモートでは、どの場合も接続先の `workingDirectory` で開きます。

シェルを終了 (`exit`) するとそのタブが閉じます。

### サブターミナル

チャットタブとターミナルタブの右に、もう 1 つのターミナルを開けます。チャットタブはヘッダーのアイコン、ターミナルタブは右上に重なった半透明のアイコンで開きます。

- タブと同じ接続先・作業ディレクトリのシェルです (`startupCommand` は実行しません)。ターミナルタブでは、ローカルならそのシェルが今いるディレクトリで開きます
- 開いているかはタブごとで、新しいタブでは閉じています。境をドラッグすると幅を変えられます
- 画面の右 (足りなければ左) に空きがあれば、ウィンドウを今の幅の半分 (最低 400px) 広げます。空きが無い時と、ほかのタブのために既に広げている時は、広げずに今の中身を 2:1 に分けます
- ✕ (チャットタブはヘッダーのアイコンでも) で閉じると、ウィンドウを広げたタブなら元の幅に戻します (広げた後に大きさを変えていれば戻しません)
- サブターミナルの中で ⌘F を押すと、スクロールバックを含めて検索できます。Enter / ⇧Enter (または ⌘G / ⌘⇧G) で次 / 前の一致へ移り、Esc で閉じます。開く時にターミナルで 1 行を選んでいれば、それを検索語にします

### コマンドライン

メニューの Beckwell → Install beckwell CLI で、`/usr/local/bin/beckwell` にアプリの実行ファイルへの symlink を作ります (書き込めない時は管理者のパスワードを尋ねます)。`.app` を移動したら、もう一度インストールしてください。

```bash
beckwell .                                 # 現在のディレクトリで新しいタブを開く
beckwell ~/workspace/my-project            # 指定したディレクトリで開く
beckwell                                   # ウィンドウを前面に出すだけ
beckwell -p "この PR をレビューして"          # 新しいタブを開き、入力欄にメッセージを入れる
git diff | beckwell                        # 標準入力の内容をメッセージにする
beckwell --submit -p "依存ライブラリを更新して" ~/workspace/my-project  # 送信まで行う
beckwell --submit ~/workspace/my-project < prompt.md                  # 標準入力の内容を送信する
beckwell -t --title "日報" --summary "毎朝の日報を作る" ~/workspace/my-project  # タブの名前と要約を指定する
beckwell -t --target amedeo --agent codex  # 入力欄が空の新しいタブを開く
beckwell -p "ls -la" --mode terminal --agent shell
```

| オプション | 内容 |
|---|---|
| `-p`, `--preset-message <TEXT>` | 新しいタブを開き、入力欄に TEXT を入れる (`--submit` が無ければ送信はしない) |
| `-s`, `--submit` | メッセージ (`-p` か標準入力) を、エージェントの準備ができ次第送信する。チャットの画面だけ |
| `-t`, `--new-tab` | 入力欄が空の新しいタブを開く |
| `--target <NAME>` | 接続先 (既定は `local`) |
| `--mode <chat\|terminal>` | 画面 (既定は `chat`) |
| `--agent <claude\|codex\|opencode\|shell>` | 起動するもの (既定は `claude`) |
| `--title <TEXT>` | タブの名前。タブをダブルクリックして付けた名前と同じ扱いで、自動の名前に置き換わりません |
| `--summary <TEXT>` | タブの要約。自動の要約 (`tabSummary`) に置き換わらず、タブを閉じるまで残ります |
| `--notify` | タブを開く時に OS の通知を出す。題は `--title`、本文は `--summary` |
| `--license` | Prints Beckwell's license and the third-party notices to stdout and exits (does not start or contact the app). The Windows release build is a GUI-subsystem program and shows nothing in a console, so redirect it there: `beckwell.exe --license > licenses.txt` |

- `DIRECTORY` を指定すると、そのディレクトリを cwd にした新しいタブを開きます (`-t` は要りません)。ローカルの相対パスは CLI を実行したディレクトリから解決するため、`beckwell .` は `beckwell "${PWD}"` と同じです。`-t` が無ければ、標準入力のメッセージと組み合わせられます (`git diff | beckwell .`)。ローカルのチャット・ターミナル両方で使えます。リモートの接続先にはフォルダ引数を指定できません。接続先の `workingDirectory` を設定してください
- `-p` も `-t` も無い時、標準入力がパイプかファイルなら、その内容をメッセージにします。端末からの入力は読みません
- `--target` / `--mode` / `--agent` / `--title` / `--summary` / `--notify` は、新しいタブを開く時だけ使います (`-p` / `-t` / `DIRECTORY` / 標準入力のどれも無ければ、警告を出して無視します)
- `--title` と `--summary` は 1 行にまとめ (改行は空白になります)、名前は 100 文字、要約は 500 文字で切ります。空白だけの値は指定なしとして扱います。チャット・ターミナルのどちらのタブにも付けられます
- 指定した名前は、タブをダブルクリックして変える・外すことができます。指定した要約を画面から変える・外す手段はありません。要約は、要約バー (`tabSummary` が有効で `display: bar` の時) か、タブにマウスを乗せた時の説明に出ます。チャットタブでは、過去のセッションの一覧にも名前と要約が出ます
- 接続先が `targets` に無い時や、その接続先で使えないエージェントを指定した時は、エラーを表示して終了します
- アプリが起動していなければ、起動時のタブの代わりに指定したタブを開きます
- メッセージ・名前・要約は、合わせて 1MB 程度までです

- `--notify` の通知は、Beckwell が前面にいても出ます。`--title` が無ければ題は `Beckwell`、`--summary` が無ければ本文はエージェントと接続先とディレクトリです。メッセージの中身は通知に出しません。macOS では、最初の 1 回に OS が通知の許可を尋ねます。許可するまで通知は出ず、コマンドの終了コードにも表れません (システム設定 → 通知 → Beckwell で変えられます。集中モードの間もバナーは出ません)

#### cron から作業を始めさせる

`--submit` を付けると、タブを開いて最初のメッセージを送るところまで自動で行います。権限の確認や質問が届いたタブには `!` が付くので、画面で答えます。

```
0 9 * * 1-5 /usr/local/bin/beckwell --submit --notify --agent claude --title "Daily report" /Users/me/workspace/my-project < /Users/me/prompts/daily.md
```

- `--title` / `--summary` を付けておくと、何のために開かれたタブかが、タブバーの名前と要約で分かります
- `--notify` を付けると、Beckwell が要求を受け取ったことを OS の通知で知らせます。知らせるのはその時だけで、エージェントを起動できたか、作業の終わり、権限の確認は知らせません。バナーは数秒で消えるので、席を外すことが多いなら、システム設定で Beckwell の通知を消えずに残るスタイルに変えてください
- アプリを更新した後は、起動し直してください。古い版が動いたままだと、新しいオプションを付けた要求は、終了コード 0 のまま捨てられます
- cron の PATH には `/usr/local/bin` が無いので、フルパスで書きます。crontab の中の `%` は改行として扱われるので、長いプロンプトはファイルから渡してください
- アプリを画面に出すので、Mac にログインしている必要があります。実行のたびに新しいタブを開き、ウィンドウが前面に出ます
- メッセージが空の時は、タブを開かずに終了コード 2 で終わります。成功 (終了コード 0) はアプリに渡したことだけを表し、エージェントの作業の結果は分かりません
- エージェントを起動できなかった時は、メッセージが入力欄の上の列に残ります。Start の後に Resume を押すと送信します

#### エージェント用のスキル

このコマンドラインの使い方を AI エージェントに教えるスキル (`skills/beckwell/SKILL.md`) を同梱しています。エージェントが、作業を別のタブに任せる時や、利用者に見せるタブを開く時に使います。

```bash
npx skills add ytyng/beckwell --skill beckwell      # ./<agent>/skills へ (このプロジェクト)
npx skills add ytyng/beckwell --skill beckwell -g   # ~/<agent>/skills へ (全プロジェクト)
```

### Quitting (macOS)

Command+Q asks before quitting ("Quit Beckwell?" as a sheet on the window), because every tab closes with the app
(chat agents and terminal sessions stop; persistent SSH sessions keep running on the server). Press Quit (the
default button, so Return works too) or Command+Q again to quit. Choosing Quit Beckwell in the app menu
with the mouse, the Dock's Quit, logging out and shutting down quit without asking.

### 落ちた時

落ちた理由を、macOS では `~/Library/Logs/Beckwell/`、Windows では `%LOCALAPPDATA%\beckwell\logs\` に残す。不具合を報告する時は、クラッシュレポートと一緒に送ってほしい。

- `panic.log`: Rust の panic のメッセージとバックトレース
- `exceptions.log` (macOS だけ): AppKit がイベントの処理中に投げた Objective-C の例外。アプリは落ちずに続くが、記録は残る

## 設定

以下の場所に設定ファイルを配置できます:

```
${HOME}/.config/beckwell/config.yaml
```

### Settings 画面

アプリのメニューの **Settings…** (Cmd+,) で、このファイルをフォームで編集できます。接続先 (`targets`) の追加・編集、起動時のタブ、タブ名と要約 (`tabSummary`)、`config_override_command` を扱います。

- API キー (`tabSummary.apiKey`) は画面に出ません。「1Password から取得 (推奨)」を選ぶと、1Password に保存する YAML と `config_override_command` に書く `op read "op://<vault>/<item>/<field>"` の例をコピーできます。「直接入力」は config.yaml に平文で書きます
- `config_override_command` が与える値は「Overridden by 1Password」と出て編集できず、config.yaml に書き戻されることもありません。**Test** はコマンドを実行して、上書きする値の数だけを出します
- 保存はファイルを書き直すので、コメントは消えます (コメントがあれば保存の前に一度確認し、最初の上書きの前のファイルを `config.yaml.bak` に残します)。コメントを残したい時は **Open config file** でエディタで開いてください
- 保存の前に設定全体を検証し、接続先の書き間違い等があれば保存しません

### 秘密を config.yaml に書かない (config_override_command)

```yaml
config_override_command: op read "op://development/beckwell/config-yaml"
```

コマンドの標準出力 (YAML) を config.yaml に重ねて読みます (取得した側が優先。マッピングは中まで混ぜ、それ以外は丸ごと置き換え)。シェルを介さないので、パイプ・リダイレクト・変数展開は使えません。60 秒でタイムアウトします。結果は config.yaml が変わるまで覚えておくので、1Password の認証は最初の 1 回だけです。取得に失敗した時は config.yaml だけで動きます。

### 設定例

```yaml
# ローカルのシェルのターミナルタブを開いた時に自動実行するコマンド
startupCommand: echo "Hello, Beckwell!"

# ローカルのチャットタブで claude を起動するディレクトリ
workingDirectory: ~/workspace/my-project

# 終了時に開いていたタブを次の起動で開き直す (省略時は true)
restoreTabs: true

# 起動時に開くタブ (省略時はローカルの Claude のチャット。開き直すタブが無い時だけ)
startupTab:
  target: local    # 省略時は local
  mode: chat       # chat / terminal
  agent: claude    # claude / codex / shell (shell は terminal のみ)

# ローカル以外の接続先
targets:
  # SSH のサーバー
  - name: my-server
    ssh: user@my-server.example.com   # ssh に渡す接続先 (~/.ssh/config の Host でもよい)
    workingDirectory: ~/workspace     # 任意
    skipPermissions: true             # 任意。権限確認を飛ばして起動する
    forwardAgent: true                # 任意。ssh のエージェントフォワーディング (既定は無効)
    avatar: ~/Pictures/my-server.png  # 任意。タブと会話の先頭に出すアイコン (http(s) の URL も可)
    opBridge:                         # 任意。op-bridge の逆トンネル (接続先から Mac の 1Password を読む)
      remoteHome: /home/user          # 接続先のホームディレクトリ (絶対パス)
      host: my-server                 # 任意。Mac 側のソケット名。省略時は name

  # Kubernetes の deployment (pod は kubectl が選ぶ)
  - name: my-pod
    kubernetes:
      kubeconfig: ~/.kube/config-my-cluster   # 任意
      context: my-context                     # 任意
      namespace: my-namespace                 # 任意
      deployment: my-deployment
      container: main                         # 任意
    workingDirectory: /workspace              # 任意
    agents: [claude]                          # 任意。codex が入っていない接続先では claude だけにする

# タブ名と要約の自動生成 (既定は無効)
tabSummary:
  enabled: true
  provider: claude-code   # claude-code / codex / fm / openai / anthropic
  display: tooltip        # tooltip (タブにマウスを乗せた時) / bar (タブバーの下の欄。3 行まで)
  model: ""               # 空なら provider ごとの既定
  command: ""             # claude-code / codex / fm で起動するコマンド。空なら claude / codex / fm
  apiKey: ""              # openai / anthropic の API キー。空なら OPENAI_API_KEY / ANTHROPIC_API_KEY
  intervalSeconds: 120    # 同じタブを作り直す最短の間隔 (15 秒以上)
```

### 利用可能な設定項目

- `startupCommand`: ローカルのシェルのターミナルタブを開いた時に、自動的にシェルで実行されるコマンド (オプション)
- `workingDirectory`: ローカルのチャットタブの `cwd` 欄が空の時に使う作業ディレクトリ (オプション)。未指定ならホームディレクトリ
- `restoreTabs`: 終了時に開いていたタブを次の起動で開き直す (オプション。既定は `true`)。状態は `tabs.json` (設定ファイルと同じディレクトリ) に置きます。`false` にすると書きもしません。「タブの復元」の節
- `startupTab`: 起動時に開くタブ (オプション)。開き直すタブが無い時 (初回の起動、タブを全部閉じて終了した時、`restoreTabs: false`) に開きます。`targets` に無い接続先を書いた時は `local` で開きます
- `targets`: ローカル以外の接続先の一覧 (オプション)
  - `name`: 新規タブの画面に出る名前。`local` は使えません
  - `ssh` か `kubernetes` のどちらか一方を書きます
  - `workingDirectory`: その接続先での作業ディレクトリ (オプション)。未指定なら、接続した時のディレクトリ
  - `agents`: その接続先で使えるエージェント (オプション)。`claude` / `codex` / `opencode` のうち使えるものを並べます。未指定なら全て。ここに無いものは、新規タブの画面で選べません (Terminal の Shell は、この設定にかかわらず選べます)
  - `skipPermissions`: `true` にすると、その接続先ではエージェントが権限確認なしで動きます (オプション。既定は `false`)。Claude は `--dangerously-skip-permissions`、Codex は承認なし・サンドボックスなし (Terminal は `--dangerously-bypass-approvals-and-sandbox`、Chat は `approval_policy=never` と `sandbox_mode=danger-full-access`) で起動します。新規タブの画面では、Agent のボタンに `Yolo` の印が付きます。Chat の Claude では、利用者への質問 (AskUserQuestion) は引き続き画面に出ます。Claude Code は root では `--dangerously-skip-permissions` を拒否するので、root で動くコンテナでは環境変数 `IS_SANDBOX=1` を設定してください
  - `forwardAgent`: `true` にすると、ssh にエージェントフォワーディング (`-A`) をさせます (オプション。`ssh` の接続先だけ)。既定は `false` で、`-a` を渡して無効にします (`~/.ssh/config` の `ForwardAgent yes` も効きません)
  - `opBridge`: [op-bridge](https://github.com/ytyng/1password-bridge) の逆トンネルを張ります (オプション。`ssh` の接続先だけ)。ターミナルタブとチャットタブのエージェントの ssh に `-o ControlPath=none -R <remoteHome>/.op-bridge/beckwell-<一意な名前>.sock:~/.op-bridge/<host>.sock` を足し、接続先の `op read` / `op run` が Mac の 1Password に読み取りを頼めるようにします。Mac で `op-bridge daemon` が動いていない (`~/.op-bridge/<host>.sock` が無い) 時は足しません。`remoteHome` は接続先のホームディレクトリの絶対パス (`:` `\` 空白は使えません)、`host` は Mac 側のソケット名と承認ダイアログに出る名前 (省略時は `name`)。接続先では先に `op-bridge setup-remote` を実行して `~/.op-bridge` を作っておきます
  - `avatar`: その接続先のアバター (オプション)。`http://` / `https://` の URL か、手元の画像ファイルのパス (絶対パスか `~/`。png / jpg / gif / webp、2MB まで)。指定すると、タブでは接続先の名前の代わりにアバターを出し (名前はマウスを乗せると出ます)、チャットタブでは会話の先頭にも出します。読み込めない時は名前の表示に戻ります。URL の画像は、タブを開くたびにその URL から読み込みます

- `tabSummary`: タブ名と要約の自動生成 (オプション。既定は無効)。下の「タブ名と要約」を参照

### タブ名と要約

`tabSummary.enabled: true` にすると、中身の変わったタブの最近の部分を LLM に渡し、タブ名と要約を付けます。画面の中身を外へ送る機能なので、既定は無効です。

| `provider` | 使うもの | 既定のモデル |
|---|---|---|
| `claude-code` | Claude Code の CLI (`claude -p`)。Claude のサブスクリプションで動きます | `haiku` |
| `codex` | Codex の CLI (`codex exec`)。ChatGPT のサブスクリプションで動きます | CLI の既定 |
| `fm` | `fm respond` (macOS のオンデバイスの Foundation Models)。Mac の外へは送りません | — |
| `openai` | OpenAI の API (`apiKey` か環境変数 `OPENAI_API_KEY`) | `gpt-6-luna` |
| `anthropic` | Anthropic の API (`apiKey` か環境変数 `ANTHROPIC_API_KEY`) | `claude-haiku-5-5` |

- **送るもの**: ターミナルタブは画面 (通常のバッファ) の末尾 120 行、チャットタブは会話 (利用者とエージェントの文、使ったツールの名前) の末尾 8,000 文字 (`fm` は 2,000 文字)、それと他のタブの名前。vim などの全画面のアプリの表示と、思考は送りません
- **いつ送るか**: 中身が変わってから 5 秒動きが無くなった時。同じタブは `intervalSeconds` (既定 120 秒) に 1 回まで、全体で同時に 1 つ。前回と同じ中身は送りません
- **CLI はツールを使えない状態で起動します**: タブの中身には指示のような文も混ざりうるので、`claude` は `--tools ""` で MCP と設定ファイルも読まずに、`codex` はコマンドの実行・画像の読み込み・ブラウザ・アプリ連携・サブエージェントを切り `~/.codex/config.toml` も読まずに、空の一時ディレクトリで起動します。CLI は常に手元で、チャットタブのエージェントと同じく対話ログインシェル経由で起動します (リモートの接続先のタブでも、要約は手元の CLI が作ります)
- **要約用の Claude Code / Codex はサンドボックスを必須にします**: Claude Code は有効化に加え、利用できない場合の続行とサンドボックス外での再実行を禁止します。Codex は `read-only` と `approval_policy=never` を指定します。Claude Code に管理者配布設定 (managed settings) がある場合は、起動引数よりその設定が優先されます。
- 失敗した時 (CLI が無い、ログインしていない、API キーが無い等) は、名前はそのままで、要約の場所に理由が出ます
- 利用者が付けた名前 (タブのダブルクリック、コマンドラインの `--title`) と、コマンドラインの `--summary` で指定した要約があるタブでは、そちらを出します。LLM への送信は続きます (自動の名前と要約は裏で更新され、名前を外すと自動の名前に戻ります)。要約を指定したタブでは、失敗した理由は出ません
- 設定はアプリの起動時に読みます (有効 / 無効と表示の場所)。`provider` などは生成のたびに読み直します
- チャットタブの名前と要約は、セッション ID ごとに設定ファイルと同じディレクトリの `session-summaries.json` (自分だけが読める権限。新しい 1000 件) に残り、過去のセッションの一覧に出ます。続きから始めた会話は、開いた時に並べた会話から作り直します。ターミナルタブの `claude` / `codex` のセッションには付きません。要約を作った後にターミナルで続けた会話は、要約に入りません
- 表示の場所は、チャットタブのヘッダー右端の `⋮` メニューの Show summary bar で、起動している間だけ切り替えられます (config.yaml は書き換えません)。バーを隠している間は、要約はタブにマウスを乗せた時の説明に出ます

設定ファイルに誤りがある時は、新規タブの画面に理由が表示され、接続先は `local` だけになります。設定ファイルは新規タブの画面を開くたびに読み直します。

SSH の接続先は、パスワードを尋ねられずに接続できる必要があります (鍵認証、または ssh-agent)。

## ライセンス

MIT License。[LICENSE](LICENSE) を参照。

同梱しているフォント (`static/fonts/RobotoMonoNerdFontMono-*.ttf`, [Nerd Fonts](https://github.com/ryanoasis/nerd-fonts) の RobotoMono) は Apache License 2.0。[static/fonts/LICENSE.txt](static/fonts/LICENSE.txt) を参照。

## Third-party licenses

The licenses of the third-party libraries and assets bundled into the app (npm packages in the web view, Rust crates, the WebView2 loader on Windows, what the Windows NSIS installer embeds, and the RobotoMono Nerd Font with its glyph sets) are in [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt). In the app, open **Beckwell → Third-Party Licenses** (directly below About Beckwell; the same menu on Windows); it shows Beckwell's own MIT license first, then the notices. `beckwell --license` prints the same text (on Windows, redirect it to a file: the release build is a GUI-subsystem program, so a console shows nothing).

The file is generated; do not edit it by hand. After adding or upgrading a dependency (npm or Cargo), updating the `vendor/beckwell-ai-chat` submodule, or changing a bundled asset, regenerate it and commit the result:

```bash
pnpm install
pnpm notices   # needs cargo-about (the version pinned in scripts/generate-third-party-notices.sh)
```

The PR CI runs `scripts/generate-third-party-notices.sh --check` and fails if the committed file is out of date.

## 参考プロジェクト

- [secondary-terminal](https://github.com/ytyng/secondary-terminal) - VSCode 拡張のターミナル実装
- [textpad](https://github.com/ytyng/textpad) - ACE エディタを使用したテキストエディタアプリ

### ローカルビルドの公証

`pnpm local-deploy` は Keychain の `cyberneura-notary` プロファイルを使用し、Developer ID 署名・Hardened Runtime・タイムスタンプ・Apple 公証・staple を検証してからインストールする。`NOTARY_PROFILE` で別プロファイルを指定できる。認証・公証に失敗した場合は既存の `/Applications/Beckwell.app` を置き換えない。起動中のセッションは終了しないため、使用中のアプリは都合のよい時に再起動する。

プロファイル未登録の Mac では `xcrun notarytool store-credentials cyberneura-notary --team-id 2YN5TLNQ9J` を実行し、公証用 Apple ID と App 用パスワードを対話入力する。認証情報は 1Password の `development/github-secrets-apple-signing/env` を参照し、ソースやログへ書かない。
