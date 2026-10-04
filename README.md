# CLI Agent Chat

Claude Code などの CLI エージェントを使いやすくするための Tauri アプリケーションです。

## 概要

このアプリは、Claude Desktop のような使い勝手を目指し、Claude Code などの CLI エージェントとのチャットを快適に行えるようにするためのターミナルアプリケーションです。

## 特徴

- **xterm.js によるターミナル表示**: WebGL レンダリングによる高速な描画と NerdFont のアイコン表示に対応
- **ACE エディタによる入力エリア**: シンタックスハイライトと VSCode 風のキーバインドをサポート
- **Command + Enter で送信**: 入力内容をターミナルに送信
- **複数タブ**: タブごとに独立したシェルと入力エリアの下書き
- **Claude Client (GUI)**: ターミナルを介さず、Claude Code と JSON (stream-json) でやりとりするチャットウィンドウ
- **Cmd + クリックでリンクを開く**: ターミナル上の URL を既定のブラウザで開く
- **ダークテーマ**: 起動時の白フラッシュなし
- **Tailwind CSS 4 によるモダンな UI**
- **シングルインスタンス**: 複数起動を防止し、既存のウィンドウを前面に表示
- **動的なリサイズ対応**: ResizeObserver によるターミナルサイズの自動調整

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
- Node.js (v18 以降)
- Rust (最新版)
- RobotoMono Nerd Font (フォントファイルが static/fonts/ に含まれています)

### インストール

```bash
# 依存関係のインストール
pnpm install

# 開発サーバーの起動
pnpm tauri dev
```

### ビルド

```bash
# プロダクションビルド
pnpm tauri build
```

## プロジェクト構造

```
cli-agent-chat/
├── src/                      # フロントエンドのソースコード
│   ├── routes/              # SvelteKit のルート
│   │   ├── +page.svelte    # メインページ (タブ・入力エリア)
│   │   ├── json/+page.svelte  # Claude Client (GUI)
│   │   └── +layout.svelte  # レイアウト
│   ├── lib/
│   │   ├── terminal-session.ts  # タブ 1 つぶんの xterm
│   │   └── show-window.ts       # 初回描画後のウィンドウ表示
│   └── app.css             # グローバルスタイル
├── src-tauri/               # Tauri (Rust) のソースコード
│   ├── src/
│   │   ├── lib.rs          # PTY セッション管理・メニュー・設定
│   │   └── claude_json.rs  # Claude Client (GUI) の子プロセス管理
│   ├── Cargo.toml          # Rust の依存関係
│   └── tauri.conf.json     # Tauri の設定
├── static/                  # 静的ファイル
│   └── fonts/              # フォントファイル
└── package.json            # Node.js の依存関係
```

## 使い方

1. アプリを起動すると、上部にターミナルが表示されます
2. 下部の入力エリアにテキストを入力します
3. Command + Enter (macOS) または Ctrl + Enter (Windows/Linux) で送信
4. 送信内容はターミナルに送られ、入力エリアはクリアされます
5. ターミナル上の URL は Cmd + クリックでブラウザで開きます

### タブ

| キー | 動作 |
|---|---|
| ⌘T | 新規タブ |
| ⌘W | タブを閉じる (最後の 1 つならアプリを隠す) |
| ⌘⇧] / ⌘⇧[ | 次 / 前のタブ |
| ⌘1〜8 | N 番目のタブ |
| ⌘9 | 最後のタブ |

新規タブでも `startupCommand` が実行されます。シェルを終了 (`exit`) するとそのタブが閉じ、最後のタブならアプリが終了します。

### Claude Client (GUI)

メニューの Shell > Claude Client (GUI) (⌘J) で、チャット形式のウィンドウが開きます。Claude Code (`claude` コマンド) を stream-json モードで起動し、応答・思考・ツール実行をブロックごとに表示します。

- 上部の `cwd` 欄で作業ディレクトリ、セレクトでモデルを指定し、Start / Restart でセッションを開始し直します
- 下部の入力欄に書いて ⌘Enter (または Send) で送信します
- ツールの実行に許可が必要な時は、Allow / Deny のボタンが表示されます
- ウィンドウを閉じる (⌘W) とセッションは終了します

`claude` コマンドがログインシェルの PATH から見つかる必要があります。

## 設定

以下の場所に設定ファイルを配置できます:

```
${HOME}/.config/cli-agent-chat/config.yaml
```

### 設定例

```yaml
# アプリ起動時に自動実行するコマンド
startupCommand: echo "Hello, CLI Agent Chat!"

# Claude Client (GUI) で claude を起動するディレクトリ
workingDirectory: ~/workspace/my-project
```

### 利用可能な設定項目

- `startupCommand`: アプリ起動時に自動的にシェルで実行されるコマンド (オプション)
- `workingDirectory`: Claude Client (GUI) の `cwd` 欄が空の時に使う作業ディレクトリ (オプション)。未指定ならホームディレクトリ

## ライセンス

MIT

## 参考プロジェクト

- [secondary-terminal](https://github.com/ytyng/secondary-terminal) - VSCode 拡張のターミナル実装
- [textpad](https://github.com/ytyng/textpad) - ACE エディタを使用したテキストエディタアプリ
