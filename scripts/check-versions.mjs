#!/usr/bin/env node
// version を書いているファイルが全部同じ値かを確かめ、その値を標準出力に出す。
// リリースの version は src-tauri/tauri.conf.json で決まる (.github/workflows/release.yml)。
// それだけを上げると Cargo.toml を読む CLI の --version などが古い番号を名乗る成果物が出て、
// 逆にそれだけを上げ忘れるとリリースが黙って起きない。
import { readFileSync } from 'node:fs';

const read = (path) => readFileSync(new URL(`../${path}`, import.meta.url), 'utf8');
const json = (path) => JSON.parse(read(path));

// TOML の [package] / Cargo.lock の [[package]] から version を拾う (依存の version と混ざらないよう、表の中だけを見る)
function tomlVersion(text, isTarget) {
  let table = [];
  // Windows の checkout は改行を CRLF にする
  for (const line of text.split(/\r?\n/)) {
    if (/^\[/.test(line)) {
      table = [line.trim()];
    } else {
      table.push(line);
      const version = line.match(/^version\s*=\s*"([^"]*)"/);
      if (version && isTarget(table)) return version[1];
    }
  }
  return undefined;
}

const packageLock = json('package-lock.json');
const found = {
  'src-tauri/tauri.conf.json': json('src-tauri/tauri.conf.json').version,
  'package.json': json('package.json').version,
  'package-lock.json': packageLock.version,
  'package-lock.json (packages[""])': packageLock.packages?.['']?.version,
  'src-tauri/Cargo.toml': tomlVersion(read('src-tauri/Cargo.toml'), (t) => t[0] === '[package]'),
  'src-tauri/Cargo.lock': tomlVersion(
    read('src-tauri/Cargo.lock'),
    (t) => t[0] === '[[package]]' && t.includes('name = "beckwell"'),
  ),
};

const expected = found['src-tauri/tauri.conf.json'];
const wrong = Object.entries(found).filter(([, version]) => !expected || version !== expected);
if (wrong.length > 0) {
  for (const [file, version] of wrong) {
    console.error(`::error::${file} says '${version ?? '(none)'}', but src-tauri/tauri.conf.json says '${expected ?? '(none)'}'`);
  }
  process.exit(1);
}
console.log(expected);
