// チャットタブの入力欄のタブ (CYBERNEURA-DEV-1486)。次の指示を書いている途中で、実行中のタスクへの質問に
// 先に答えたい時のために、入力欄の中身を切り替えられるようにする。
//
// 入力欄 (ACE) は 1 つのまま、前面のタブの文字だけを ACE に出し、裏のタブの文字はここで持つ。
// slots[active] は ACE に出ている文字の写しで、切り替える時に ACE の今の文字で書き直す。

/** タブの数の上限 (タブの番号を 1 桁に収める) */
export const MAX_INPUT_TABS = 9;

export type InputTabs = {
  /** タブごとの文字。前面のタブ (active) の分は、切り替える時点の ACE の文字で書き直す */
  slots: string[];
  active: number;
};

export function initialInputTabs(text = ''): InputTabs {
  return { slots: [text], active: 0 };
}

/**
 * index のタブへ切り替える。current は ACE の今の文字。
 * 離れるタブが空で、ほかにタブがあれば閉じる (送った後のタブや、開いただけのタブを溜めないため。
 * 閉じるボタンを置かずに済む)。返す text を ACE に出す
 */
export function switchInputTab(tabs: InputTabs, current: string, index: number): InputTabs & { text: string } {
  if (index < 0 || index >= tabs.slots.length || index === tabs.active) {
    return { ...tabs, text: current };
  }
  let slots = tabs.slots.map((slot, i) => (i === tabs.active ? current : slot));
  let active = index;
  if (current.trim() === '' && slots.length > 1) {
    slots = slots.filter((_, i) => i !== tabs.active);
    if (tabs.active < index) active--;
  }
  return { slots, active, text: slots[active] };
}

/**
 * 空のタブを末尾に足して切り替える。上限なら何もしない (返す text は current のまま)。
 * 離れるタブは空でも閉じない (空のタブで + を押しても何も起きないように見えてしまう。次に離れる時に閉じる)
 */
export function addInputTab(tabs: InputTabs, current: string): InputTabs & { text: string } {
  if (tabs.slots.length >= MAX_INPUT_TABS) return { ...tabs, text: current };
  const slots = [...tabs.slots.map((slot, i) => (i === tabs.active ? current : slot)), ''];
  return { slots, active: slots.length - 1, text: '' };
}

/** 文字のあるタブの番号 (0 始まり)。前面のタブは current で判定する */
export function filledInputTabs(tabs: InputTabs, current: string): number[] {
  return tabs.slots.flatMap((slot, i) => ((i === tabs.active ? current : slot).trim() ? [i] : []));
}

/**
 * 下書きとして記録する文字 (閉じる前の確認・タブの復元・Move… の持ち越し)。記録は 1 つの文字なので、
 * 文字のあるタブを順に空行でつなぐ (裏のタブの文字を黙って失わないため。開き直すと 1 つのタブにまとまる)。
 * 空白は空かどうかの判定にだけ使い、文字はそのまま残す (行頭のインデントを削らない)。
 * タブが 1 つだけならその文字をそのまま返す (以前と同じ)
 */
export function inputTabsDraft(tabs: InputTabs, current: string): string {
  if (tabs.slots.length === 1) return current;
  return filledInputTabs(tabs, current)
    .map((i) => (i === tabs.active ? current : tabs.slots[i]))
    .join('\n\n');
}
