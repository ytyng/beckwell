このプロジェクトは、 Claude Code などの CLIエージェントを使いやすくするためのアプリです。

結果的に、Claude Desktop のような使い勝手を目指します。

Claude Desktop は、トークン上限が厳しいため、Claude Code を使ってチャットもできるようにしたい意図があります。

現在、内容は全く書かれておらず、Tauri の初期セットアップが終わっただけの状態です。

# 画面構成

上部に CLIターミナルが表示されます。
下部 60px に、ユーザーの入力エリアが表示されます。

## CLIターミナル
アプリUIの上部に表示されます。
xterm.js (WebGL モード)を使ってターミナルを実装してください。

シェルバックエンドは Rust で実装してください。

## ユーザー入力エリア
アプリUIの下部に表示されます。
ACE を使って、テキスト入力エリアが実装されています。

Command + Enter で入力内容がCLIターミナル送信され、送信された内容は消えます。

# 設定ファイル

${HOME}/.config/cli-agent-chat/config.yaml

に設定ファイルが保存されます。

# 参考アプリ
## secondary-terminal
/Users/ytyng/workspace/secondary-terminal

VSCode の機能拡張です。基本的な構成はこのアプリと同じです。

なお、secondary-terminal では、シェルバックエンドは Python を使っていますが、
このアプリでは、シェルバックエンドは Rust で実装してください。


## textpad
/Users/ytyng/workspace/textpad
ACE を使ったテキストエディタアプリです。
ACE の使い方や、config.yaml の読み込み方法を参考にしてください。
