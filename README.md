# CLI Agent Chat

Claude Code などの CLI エージェントを使いやすくするための Tauri アプリケーションです。

## 概要

このアプリは、Claude Desktop のような使い勝手を目指し、Claude Code などの CLI エージェントとのチャットを快適に行えるようにするためのターミナルアプリケーションです。

## 特徴

- **xterm.js によるターミナル表示**: WebGL レンダリングによる高速な描画と NerdFont のアイコン表示に対応
- **ACE エディタによる入力エリア**: シンタックスハイライトと VSCode 風のキーバインドをサポート
- **Command + Enter で送信**: 入力内容をターミナルに送信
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
npm install

# 開発サーバーの起動
npm run tauri dev
```

### ビルド

```bash
# プロダクションビルド
npm run tauri build
```

## プロジェクト構造

```
cli-agent-chat/
├── src/                      # フロントエンドのソースコード
│   ├── routes/              # SvelteKit のルート
│   │   ├── +page.svelte    # メインページ
│   │   └── +layout.svelte  # レイアウト
│   └── app.css             # グローバルスタイル
├── src-tauri/               # Tauri (Rust) のソースコード
│   ├── src/
│   │   └── lib.rs          # メインロジック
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

## 設定

以下の場所に設定ファイルを配置できます:

```
${HOME}/.config/cli-agent-chat/config.yaml
```

### 設定例

```yaml
# アプリ起動時に自動実行するコマンド
startupCommand: echo "Hello, CLI Agent Chat!"
```

### 利用可能な設定項目

- `startupCommand`: アプリ起動時に自動的にシェルで実行されるコマンド (オプション)

## ライセンス

MIT

## 参考プロジェクト

- [secondary-terminal](https://github.com/ytyng/secondary-terminal) - VSCode 拡張のターミナル実装
- [textpad](https://github.com/ytyng/textpad) - ACE エディタを使用したテキストエディタアプリ
