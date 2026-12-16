# アプリアイコン

## 原画と書き出し

- `icon.svg`: 原画。余白なしの角丸の背景と図柄
- `small-glyph.svg`: 16px / 32px 用の図柄。背景なしで、目と蝶ネクタイを大きくしてある

SVG を変えたら、リポジトリルートで次を実行する (`rsvg-convert` は `brew install librsvg`)。

```sh
cd resources/app-icons
rsvg-convert -w 820 -h 820 --page-width 1024 --page-height 1024 --left 102 --top 102 icon.svg -o mac-source.png
rsvg-convert -w 1024 -h 1024 icon.svg -o windows-source.png
rsvg-convert -h 1024 small-glyph.svg -o small-glyph.png
cd ../..

# icon.icns と Assets.car
swift scripts/macos-icon.swift --generate

# それ以外。-o を付けないと src-tauri/icons/ の macOS 用の画像が上書きされる
T=$(mktemp -d)
pnpm tauri icon "$PWD/resources/app-icons/mac-source.png" -o "$T/mac"
pnpm tauri icon "$PWD/resources/app-icons/windows-source.png" -o "$T/win"
cp "$T"/mac/{32x32,128x128,128x128@2x,icon}.png src-tauri/icons/
cp "$T"/win/{icon.ico,Square*.png,StoreLogo.png} src-tauri/icons/
cp "$T/win/icon.png" static/favicon.png
```

背景色を変える時は、`scripts/macos-icon.swift` の小サイズの背景色もそろえる。

# macOS のアプリアイコン

macOS への登録は `Assets.car` の `Beckwell` アプリアイコンを使う。
`src-tauri/Info.plist` の `CFBundleIconName` と、`tauri.conf.json` のリソースマッピングで
`Contents/Resources/Assets.car` を参照する。`.icns` は互換用にも残す。

ICNS だけの登録では macOS 27 の小さい一覧に白っぽい枠が付く。
透明な角を背景色で塗っても消えず、アセットカタログとして登録すると消えることを
NSWorkspace の描画で確認した。これは図柄の余白や画像ファイル内の枠ではない。

手元のアプリとの比較では、Bitdefender CoreSecurity は `Assets.car` のサイズ別画像を、
Claude / ChatGPT は同ファイル内に背景色・グラデーションと図柄を分けたレイヤー構成を持つ。
本アプリでは Bitdefender と同じサイズ別画像の登録方法を採用する。
背景色を Info.plist の独立したキーで指定する方式ではない。

`icon-16.png` / `icon-32.png` は通常解像度の小サイズ用生成画像。
外形は固定した `small-background-16.png` / `small-background-32.png` のアルファを使う。
背景は `#ffc94d` で、外形の角丸・アルファは維持する。
`small-glyph.png` を縦横比を保って中央に配置し、長辺をキャンバスの 80% にする。
長辺側の両端に約 10% の余白を確保するための調整であり、背景の外側に透明な余白を追加するものではない。

16px の専用画像は必須ではなく、省けば macOS が大きい画像を縮小する。
ここでは小サイズでの見え方を調整するために残している。

### 小さい一覧表示と Dock

通常解像度の `ic04` (16px) / `ic05` (32px) だけ外側の余白を減らす。
同じ 32px でも Retina 用の `ic11` (16pt @2x) は別の画像。
Retina 用と 128px 以上は、背景の外側に四辺約 10% の透明な余白を取る。
`mac-source.png` の元の余白が約 10% なので、背景と図柄の比率をそのまま使う。
生成元を固定し、繰り返し実行しても拡大や画質劣化が累積しないようにする。
ただし macOS 27 の NSWorkspace 描画では外側 10% / 7% のどちらも、64pt @2x の
背景外形が 104×104px になる。別 ID の一時アプリでも同じで、原画像の拡大が
そのまま OS 上の表示拡大になるわけではない。素材の寸法と実描画の寸法を分けて確認する。
アセットカタログで背景を全面表示し、図柄の周囲に余白を取る。
48pt @2x / 64pt @2x / 128pt @1x・@2x の
描画は、同時に作った ICNS のみの比較用アプリと画素を比較して検証する。
Dock 専用・設定画面専用という区別は ICNS に無いので、極端に小さくした Dock などで
16px / 32px の通常解像度を使う場合には、この調整も反映される。

[Apple の現行 HIG](https://developer.apple.com/design/human-interface-guidelines/app-icons) は
背景を full-bleed・不透明にし、角丸は OS のマスクへ任せる設計を推奨する。
これは Icon Composer を含む現行設計の指針で、既存 ICNS の全サイズを余白なしに
変更すべきという意味ではない。本アプリでは小サイズの図柄の余白と、Dock 用の背景の外側の余白を別々に調整する。

### 格納形式と検証

`icp4` / `icp5` に PNG を格納すると、ImageIO では正常に読めても IconServices では
色化けする。16px / 32px の通常解像度は `ic04` / `ic05` の ARGB に格納する。
Retina 用の `ic11` / `ic12` と大サイズは PNG のままでよい。
[同じ不具合の修正例](https://github.com/electron-userland/electron-builder-binaries/pull/220)。

リポジトリルートで次を実行する (macOS / Xcode Command Line Tools が必要):

```sh
# 固定した原画像と背景マスクから全サイズを再生成 (既存の生成物は不要)。小サイズは図柄の長辺側の両端 10%、大サイズは外側 10%。
swift scripts/macos-icon.swift --generate

# 小サイズだけ原画像から置き換える。大サイズ・先頭の 1024px は保持する。
# Assets.car も同期して生成する (Xcode の actool が必要)。
swift scripts/macos-icon.swift --repair

# ICNS が更新済みの場合に Assets.car だけ生成する。
swift scripts/macos-icon.swift --catalog

# ICNS の色化けと、アプリとしての登録・描画を検証する。CI でも実行する。
swift scripts/macos-icon.swift
```

検証には `GetIconRefFromIconFamilyPtr` / `PlotIconRefInContext` を使う。
前者は非推奨だが、今回の色化けを起こすデコーダーを直接通せる。
通常の PNG 抽出・NSImage の読み込みだけでは検出できない。
IconServices にアクセスできない sandbox では描画できず、検証も失敗する。
失敗時の actual / expected PNG は一時ディレクトリ (または環境変数 `ICON_ARTIFACTS`)
へ保存する。実アプリの起動やシステム設定の変更は不要。

さらに一時的な `.app` を作り、実際の Info.plist とリソースマッピングを使って
NSWorkspace からアイコンを取得する。16 / 20 / 32pt の通常表示は PNG を直接登録した
比較用アプリと、48 / 64 / 128pt の大サイズは同じ ICNS を登録した版と画素を比較する。
これにより色化けだけでなく、アセット登録漏れによる枠の再発も検出する。

`Assets.car` は ICNS と同じく生成物としてリポジトリに含める。
生成時は ICNS 内の Retina・大サイズ PNG と小サイズの原画像を一時的な
`.xcassets` に展開し、`actool` でコンパイルする。actool が併せて生成する ICNS は使わない。

1Password 向けに、大きいサイズを先頭に置く順序は維持する。
`pnpm tauri icon` などで ICNS を作り直した場合は、原画像も更新し、順序とこの検証を確かめる。

生成済み PNG と ICNS 内の PNG は sRGB を明示している。検証では PNG の色メタデータも
独立に読み、sRGB の欠落や矛盾したガンマ・ICC タグを拒否する。他アプリで発生した
PNG 再読込→書出しによる gAMA=2.2 の混入を防ぐため。小サイズ背景マスクは
アルファだけを使うので色メタデータ検査の対象に含めない。
