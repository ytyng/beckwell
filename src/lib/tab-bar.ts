// タブバーの見た目のうち、状態で変わる部分 (CYBERNEURA-DEV-1105)。
//
// 文字列を組み立てるだけの関数にしてあるのは、+page.svelte が Tauri に依存していて vitest で mount
// できないため。タブの色は 3 段: 前面 / 裏 / 利用者の返事待ち。返事待ちは前面でも裏でも同じ琥珀色で、
// 裏にあるタブが Allow / Deny を待っていることをタブバーで分かるようにする。

/** 返事待ちのタブに出すバッヂの文字。`title` 属性の説明と対で使う */
export const WAITING_BADGE = '!';
export const WAITING_TITLE_SUFFIX = ' — waiting for your input';

/**
 * タブ 1 つの文字色・背景のクラス。
 *
 * クラス名は完全な文字列で書く (Tailwind はソースを文字列で走査するので、`text-[${color}]` のように
 * 組み立てると CSS が生成されない)。琥珀色 `#e3b341` は +page.svelte のバッヂの背景と同じ値。
 */
export function tabClasses(active: boolean, waiting: boolean): string {
  if (waiting) {
    return active ? 'text-[#e3b341]' : 'text-[#e3b341] bg-[#2a2410] hover:bg-[#33300f]';
  }
  return active ? 'text-[#e5e5e5]' : 'text-[#8a8a8a] hover:text-[#c5c5c5] hover:bg-[#1d1d1d]';
}

/** `title` 属性 (ホバーで出る説明)。返事待ちの時はその旨を足す */
export function tabTitle(title: string, waiting: boolean): string {
  return waiting ? `${title}${WAITING_TITLE_SUFFIX}` : title;
}

// 接続先のアバター (CYBERNEURA-DEV-1146)。アバターのある接続先のタブは、タイトルの先頭の接続先の名前を
// アバターに置き換える。名前はホバーで出す説明 (`title` 属性) に残す

/** タブに出す文字。アバターを出す時は、先頭の `<接続先>: ` を落とす (タイトルが接続先の名前だけなら空) */
export function tabLabel(title: string, target: string, hasAvatar: boolean): string {
  if (!hasAvatar) return title;
  if (title === target) return '';
  const prefix = `${target}: `;
  return title.startsWith(prefix) ? title.slice(prefix.length) : title;
}

/**
 * アバターを出すタブの、ホバーの説明に使うタイトル。接続先の名前を含んでいなければ前に足す
 * (ターミナルタブはシェルが付けた題に替わり、接続先の名前が消えることがある)
 */
export function tabHoverTitle(title: string, target: string, hasAvatar: boolean): string {
  if (!hasAvatar || title === target || title.startsWith(`${target}: `)) return title;
  return `${target}: ${title}`;
}

// タブ名と要約 (CYBERNEURA-DEV-1198)。要約をホバーで出す設定 (tabSummary.display: tooltip) の時は、
// ホバーの説明の 2 行目以降に要約を足す

/** ホバーの説明。要約があれば空行を挟んで足す */
export function tabSummaryTitle(title: string, summary: string | undefined): string {
  return summary ? `${title}\n\n${summary}` : title;
}

// タブの番号のインジケーター (CYBERNEURA-DEV-1240)。チャットタブのエージェントが動いている間 (起動中と応答中) は、
// 番号を黄色の丸の上に載せる。以前はチャットタブのヘッダー右端の丸で出していたが、前面のタブの分しか見えず、
// 場所も目に入りにくかった

/**
 * タブの番号 (1〜9) のクラス。動いている間は黄色の丸に濃い文字、それ以外は従来の灰色の文字。
 * 丸の大きさは返事待ちのバッヂ (`w-3.5 h-3.5`) と揃える
 */
export function tabNumberClasses(working: boolean): string {
  return working
    ? 'inline-flex items-center justify-center w-3.5 h-3.5 rounded-full bg-amber-400 text-[#141414] text-[9px] font-bold leading-none'
    : 'text-[10px] text-[#666]';
}

/** 番号の無いタブ (10 番目以降) で、動いている間だけ出す丸のクラス */
export const TAB_WORKING_DOT_CLASSES = 'w-2 h-2 rounded-full bg-amber-400';
