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

// 黄色の丸は脈打つように動かす (CYBERNEURA-DEV-1485)。丸の拡大縮小・明滅と、外へ広がって消える輪は
// app.css の `.tab-working-indicator` が擬似要素で描く。番号の文字は動かさない (読みにくくなるため)

/** 動いている間の丸 (番号の背景と、番号の無いタブの丸) に付ける、アニメーションのクラス */
export const TAB_WORKING_INDICATOR_CLASS = 'tab-working-indicator';

/**
 * タブの番号 (1〜9) のクラス。動いている間は黄色の丸に濃い文字、それ以外は従来の灰色の文字。
 * 丸の大きさは返事待ちのバッヂ (`w-3.5 h-3.5`) と揃える。丸そのものは `TAB_WORKING_INDICATOR_CLASS` が描く
 */
export function tabNumberClasses(working: boolean): string {
  return working
    ? `${TAB_WORKING_INDICATOR_CLASS} inline-flex items-center justify-center w-3.5 h-3.5 text-[#141414] text-[9px] font-bold leading-none`
    : 'text-[10px] text-[#666]';
}

/** 番号の無いタブ (10 番目以降) で、動いている間だけ出す丸のクラス */
export const TAB_WORKING_DOT_CLASSES = `${TAB_WORKING_INDICATOR_CLASS} w-2 h-2`;

// 利用者が付けるタブ名 (CYBERNEURA-DEV-1512)。タブをダブルクリックすると名前を入力できる。
// 利用者が付けた名前 (`TabInfo.userTitle`) は、LLM のタブ名 (`autoTitle`) やシェル・エージェントが付ける題 (`title`) より
// 優先して出し、それらが変わっても置き換えない。空にすると自動の名前に戻る

/** 利用者が付ける名前の長さの上限 (文字数。タブの幅は max-w で切るので、これは保存する値の歯止め) */
export const USER_TITLE_MAX_LENGTH = 100;

/**
 * 入力された名前を保存する形に整える。前後の空白を落とし、改行・タブなどの制御文字と連続する空白を 1 つの空白にし、
 * 上限で切る (サロゲートペアを割らないよう文字単位で数える)。空になったら undefined (名前を外す)
 */
export function normalizeUserTitle(input: string): string | undefined {
  return normalizeOneLine(input, USER_TITLE_MAX_LENGTH);
}

function normalizeOneLine(input: string, maxLength: number): string | undefined {
  // eslint-disable-next-line no-control-regex
  const cleaned = input.replace(/[\u0000-\u001f\u007f\s]+/gu, ' ').trim();
  if (!cleaned) return undefined;
  return Array.from(cleaned).slice(0, maxLength).join('').trimEnd();
}

/** タブバーに出す名前。利用者が付けた名前 > LLM が付けた名前。どちらも無ければ undefined (呼び出し側が題から作る) */
export function tabNameOverride(userTitle: string | undefined, autoTitle: string | undefined): string | undefined {
  return userTitle ?? autoTitle;
}

// 利用者が指定する要約。コマンドラインの `--summary` で付ける (`TabInfo.userSummary`)。名前と同じく LLM の要約 (`summary`) より
// 優先して出し、LLM の要約が変わっても置き換えない。画面から変える・外す手段は無い (タブを閉じるまで残る)

/** 利用者が指定する要約の長さの上限 (文字数。LLM の要約は 200 文字ほど。これは保存する値の歯止め) */
export const USER_SUMMARY_MAX_LENGTH = 500;

/** 指定された要約を保存する形に整える (名前と同じく 1 行にして上限で切る)。空になったら undefined */
export function normalizeUserSummary(input: string): string | undefined {
  return normalizeOneLine(input, USER_SUMMARY_MAX_LENGTH);
}

/** 画面に出す要約。利用者が指定した要約 > LLM の要約 */
export function tabSummaryOverride(userSummary: string | undefined, summary: string | undefined): string | undefined {
  return userSummary ?? summary;
}
