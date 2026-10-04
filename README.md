# CLI Agent Chat

Claude Code などの CLI エージェントを使いやすくするための Tauri アプリケーションです。

## 概要

このアプリは、Claude Desktop のような使い勝手を目指し、Claude Code などの CLI エージェントとのチャットを快適に行えるようにするためのアプリケーションです。ウィンドウは 1 つで、タブごとに「チャット」か「ターミナル」を選べます。

## 特徴

- **チャットタブ**: ターミナルを介さず、Claude Code と JSON (stream-json) でやりとりするチャット画面。起動時に開くタブ
- **ターミナルタブ**: xterm.js (WebGL レンダリング、NerdFont 対応) のターミナルと、ACE エディタの入力エリア。Command + Enter で入力内容をターミナルに送信
- **複数タブ**: チャットとターミナルを同じタブバーに並べて使える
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
│   │   ├── +page.svelte    # メインページ (タブ・ターミナル用の入力エリア)
│   │   └── +layout.svelte  # レイアウト
│   ├── lib/
│   │   ├── ChatTab.svelte       # チャットタブ 1 つぶんの画面
│   │   ├── terminal-session.ts  # ターミナルタブ 1 つぶんの xterm
│   │   └── show-window.ts       # 初回描画後のウィンドウ表示
│   └── app.css             # グローバルスタイル
├── src-tauri/               # Tauri (Rust) のソースコード
│   ├── src/
│   │   ├── lib.rs          # PTY セッション管理・メニュー・設定
│   │   └── claude_json.rs  # チャットタブの claude 子プロセス管理
│   ├── Cargo.toml          # Rust の依存関係
│   └── tauri.conf.json     # Tauri の設定
├── static/                  # 静的ファイル
│   └── fonts/              # フォントファイル
└── package.json            # Node.js の依存関係
```

## 使い方

アプリを起動すると、チャットタブが 1 つ開きます。タブバー右端の `+` でチャットタブ、`>_` でターミナルタブを追加できます。

### タブ

| キー | 動作 |
|---|---|
| ⌘T | 新規チャットタブ |
| ⌘⇧T | 新規ターミナルタブ |
| ⌘W | タブを閉じる (タブが無い時はアプリを隠す) |
| ⌘⇧] / ⌘⇧[ | 次 / 前のタブ |
| ⌘1〜8 | N 番目のタブ |
| ⌘9 | 最後のタブ |

最後のタブを閉じてもアプリは終了せず、タブが無い画面になります。終了は ⌘Q です。

### チャットタブ

Claude Code (`claude` コマンド) を stream-json モードで起動し、応答・思考・ツール実行をブロックごとに表示します。

- 上部の `cwd` 欄で作業ディレクトリ、セレクトでモデルを指定し、Start / Restart でセッションを開始し直します
- 下部の入力欄に書いて ⌘Enter (または Send) で送信します
- ツールの実行に許可が必要な時は、Allow / Deny のボタンが表示されます
- タブを閉じるとセッションは終了します

`claude` コマンドがログインシェル (`$SHELL`) の PATH から見つかる必要があります。`$SHELL` は sh 互換 (zsh / bash など) を前提にしており、fish や tcsh では起動できません。

### ターミナルタブ

1. 上部にターミナル、下部に入力エリアが表示されます
2. 入力エリアにテキストを入力し、Command + Enter (macOS) または Ctrl + Enter (Windows/Linux) で送信します
3. 送信内容はターミナルに送られ、入力エリアはクリアされます
4. ターミナル上の URL は Cmd + クリックでブラウザで開きます

ターミナルタブを開くたびに `startupCommand` が実行されます。シェルを終了 (`exit`) するとそのタブが閉じます。

## 設定

以下の場所に設定ファイルを配置できます:

```
${HOME}/.config/cli-agent-chat/config.yaml
```

### 設定例

```yaml
# ターミナルタブを開いた時に自動実行するコマンド
startupCommand: echo "Hello, CLI Agent Chat!"

# チャットタブで claude を起動するディレクトリ
workingDirectory: ~/workspace/my-project
```

### 利用可能な設定項目

- `startupCommand`: ターミナルタブを開いた時に自動的にシェルで実行されるコマンド (オプション)
- `workingDirectory`: チャットタブの `cwd` 欄が空の時に使う作業ディレクトリ (オプション)。未指定ならホームディレクトリ

## ライセンス

MIT

## 参考プロジェクト

- [secondary-terminal](https://github.com/ytyng/secondary-terminal) - VSCode 拡張のターミナル実装
- [textpad](https://github.com/ytyng/textpad) - ACE エディタを使用したテキストエディタアプリ
