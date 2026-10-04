# CLI Agent Chat

Claude Code などの CLI エージェントを使いやすくするための Tauri アプリケーションです。

## 概要

このアプリは、Claude Desktop のような使い勝手を目指し、Claude Code などの CLI エージェントとのチャットを快適に行えるようにするためのターミナルアプリケーションです。

## 特徴

- **xterm.js によるターミナル表示**: WebGL レンダリングによる高速な描画と NerdFont のアイコン表示に対応
- **ACE エディタによる入力エリア**: シンタックスハイライトと VSCode 風のキーバインドをサポート
- **Command + Enter で送信**: 入力内容をターミナルに送信
- **複数タブ**: タブごとに独立したシェルと入力エリアの下書き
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
│   │   └── +layout.svelte  # レイアウト
│   ├── lib/
│   │   └── terminal-session.ts  # タブ 1 つぶんの xterm
│   └── app.css             # グローバルスタイル
├── src-tauri/               # Tauri (Rust) のソースコード
│   ├── src/
│   │   └── lib.rs          # PTY セッション管理・メニュー・設定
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
