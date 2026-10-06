#!/bin/sh
# .app をビルド・署名して /Applications に移動する。
# プロジェクト内の .app は定期バッチで消されるため、ビルド後は bundle ディレクトリに残さない。
set -eu

cd "$(dirname "$0")/.."

# 同じ証明書で署名し続けないと、macOS がフォルダへのアクセスなどの許可をビルドのたびに聞き直す
# (証明書で署名していないビルドは、ビルドごとに別のアプリとして扱われる)
SIGN_IDENTITY="${SIGN_IDENTITY:-Developer ID Application: Cyberneura K.K. (2YN5TLNQ9J)}"
DEST_DIR="${DEST_DIR:-/Applications}"

product_name="$(node -p "require('./src-tauri/tauri.conf.json').productName")"
bundle="src-tauri/target/release/bundle/macos/${product_name}.app"
dest="${DEST_DIR}/${product_name}.app"

rm -rf "$bundle"
pnpm tauri build --bundles app

# Tauri に署名させると Developer ID では --timestamp と Hardened Runtime が付く。
# どちらも公証のためのもので、ローカル配置には要らない。timestamp はオフラインだと失敗する
codesign --force --deep --timestamp=none --sign "$SIGN_IDENTITY" "$bundle"
codesign --verify --deep --strict "$bundle"

# 別ボリュームへの移動は途中で失敗しうるので、移し終えてから古い版を消す
staging="${dest}.new"
rm -rf "$staging"
mv "$bundle" "$staging"
rm -rf "$dest"
mv "$staging" "$dest"

echo "Deployed: $dest"
codesign -dv --verbose=2 "$dest" 2>&1 | grep '^Authority=' | head -1
echo "If ${product_name} is running, restart it to use the new build."
