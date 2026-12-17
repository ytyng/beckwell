import type { AgentState } from '$lib/chat/waiting';

// タブバーの見た目のうち、状態で変わる部分 (CYBERNEURA-DEV-1105)。
//
// 文字列を組み立てるだけの関数にしてあるのは、Tauri の IPC をモックしなくてもテストできるように。タブの色は 3 段: 前面 / 裏 / 利用者の返事待ち。返事待ちは前面でも裏でも同じ赤で、
// 裏にあるタブが Allow / Deny を待っていることをタブバーで分かるようにする。

/** 返事待ちのタブに出すバッヂの文字。`title` 属性の説明と対で使う */
export const WAITING_BADGE = '!';
export const WAITING_TITLE_SUFFIX = ' — waiting for your input';

/**
 * タブ 1 つの文字色・背景のクラス。
 *
 * クラス名は完全な文字列で書く (Tailwind はソースを文字列で走査するので、`text-[${color}]` のように
 * 組み立てると CSS が生成されない)。琥珀色にしないのは、黄色の丸が「エージェントが動いている」の意味なので。
 */
export function tabClasses(active: boolean, waiting: boolean): string {
  if (waiting) {
    return active ? 'text-[#ff8a80]' : 'text-[#ff8a80] bg-[#331416] hover:bg-[#40191c]';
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

// タブの番号のインジケーター。チャットタブのエージェントの状態を、番号の背景の丸で示す:
// 動いている間は黄色 (脈打つ)、返事待ちは赤 (点滅)、指示待ちは緑 (動かない)。
// 動く丸は app.css が擬似要素で描く。番号の文字は動かさない (読みにくくなるため)

/** 動いている間の丸のクラス (app.css) */
export const TAB_WORKING_INDICATOR_CLASS = 'tab-working-indicator';
/** 返事待ちの丸のクラス (app.css) */
export const TAB_ANSWER_INDICATOR_CLASS = 'tab-answer-indicator';

// 返事待ちだけ白い文字にするのは、丸が消えかけて暗い背景が見えている間も読めるように
const TAB_INDICATORS: Record<Exclude<AgentState, 'stopped'>, { circle: string; text: string; label: string }> = {
  working: { circle: TAB_WORKING_INDICATOR_CLASS, text: 'text-[#141414]', label: 'working' },
  'needs-answer': { circle: TAB_ANSWER_INDICATOR_CLASS, text: 'text-white', label: 'waiting for your answer' },
  'needs-prompt': { circle: 'rounded-full bg-[#3fb950]', text: 'text-[#141414]', label: 'ready for your next prompt' },
};

const indicatorOf = (state: AgentState | undefined) => (state && state !== 'stopped' ? TAB_INDICATORS[state] : undefined);

/** タブの番号 (1〜9) のクラス。丸を出さない時 (停止中、チャットタブ以外) は灰色の文字だけ */
export function tabNumberClasses(state: AgentState | undefined): string {
  const indicator = indicatorOf(state);
  return indicator
    ? `${indicator.circle} inline-flex items-center justify-center w-3.5 h-3.5 ${indicator.text} text-[9px] font-bold leading-none`
    : 'text-[10px] text-[#666]';
}

/** 番号の無いタブ (10 番目以降) に出す丸のクラス。出さない時は undefined */
export function tabDotClasses(state: AgentState | undefined): string | undefined {
  const indicator = indicatorOf(state);
  return indicator && `${indicator.circle} w-2 h-2`;
}

/** 丸の意味の読み上げ用の文字。丸を出さない時は undefined */
export function tabIndicatorLabel(state: AgentState | undefined): string | undefined {
  return indicatorOf(state)?.label;
}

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
