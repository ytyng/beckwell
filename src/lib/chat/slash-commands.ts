// チャットタブの入力欄で使うスラッシュコマンド (`/model` など) の補完
import type { SlashCommand } from '$ai-chat/types.ts';

// エージェントではなく、チャットタブが自分で処理するコマンド。
// stream-json の Claude Code には /resume が無い (ターミナルの画面で選ぶコマンドのため)
const APP_COMMANDS: SlashCommand[] = [
  { name: 'resume', description: 'Resume a previous session in this directory (shows the list)', argumentHint: '' },
];

// エージェントが報告したコマンドに、チャットタブのコマンドを足す (同じ名前があれば、チャットタブのものを優先する)
export function withAppCommands(commands: SlashCommand[]): SlashCommand[] {
  const names = new Set(APP_COMMANDS.map((command) => command.name));
  return [...APP_COMMANDS, ...commands.filter((command) => !names.has(command.name))];
}

// 入力がチャットタブの /resume か
export function isResumeCommand(text: string): boolean {
  return /^\/resume\s*$/.test(text);
}

// 入力が、commands のどれか (/名前 と 1 行の引数) か。複数行のものは普通のメッセージとして送る
export function matchesCommand(text: string, commands: SlashCommand[]): boolean {
  const match = text.trim().match(/^\/([\w:.-]+)(?:[ \t][^\n]*)?$/);
  return match !== null && commands.some((command) => command.name === match[1]);
}

// カーソルより前がコマンド名の途中か。コマンドはメッセージの先頭にある時だけ効くので、1 行目の行頭だけを対象にする
export function isCommandPrefix(row: number, textBeforeCursor: string): boolean {
  return row === 0 && /^\/[\w:.-]*$/.test(textBeforeCursor);
}

const META_LENGTH = 20;

// ACE の補完の候補
export function commandCompletions(commands: SlashCommand[]) {
  return commands.map((command, index) => ({
    caption: `/${command.name}`,
    // 引数を続けて打てるよう、空白まで入れる
    value: `/${command.name} `,
    // 候補の右側に出る。長いと名前の表示が削られるので切り詰める
    meta: command.argumentHint.length > META_LENGTH ? `${command.argumentHint.slice(0, META_LENGTH - 1)}…` : command.argumentHint,
    docText: command.description,
    // 絞り込みの一致度が同じ候補は、渡した順 (チャットタブのコマンド、エージェントが報告した順) に並べる
    score: commands.length - index,
  }));
}
