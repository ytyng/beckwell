// Completion of slash commands (`/model` etc.) in the chat tab's input field
import type { SlashCommand } from '$ai-chat/types.ts';

// Commands the chat tab handles itself rather than the agent.
// Claude Code in stream-json has no /resume (it is a command for choosing on the terminal screen)
const APP_COMMANDS: SlashCommand[] = [
  { name: 'resume', description: 'Resume a previous session in this directory (shows the list)', argumentHint: '' },
];

// Add the chat tab's commands to the commands reported by the agent (if a name is the same, the chat tab's one wins)
export function withAppCommands(commands: SlashCommand[]): SlashCommand[] {
  const names = new Set(APP_COMMANDS.map((command) => command.name));
  return [...APP_COMMANDS, ...commands.filter((command) => !names.has(command.name))];
}

// Whether the input is the chat tab's /resume
export function isResumeCommand(text: string): boolean {
  return /^\/resume\s*$/.test(text);
}

// Whether the input is one of commands (/name plus a one-line argument). Multi-line input is sent as a normal message
export function matchesCommand(text: string, commands: SlashCommand[]): boolean {
  const match = text.trim().match(/^\/([\w:.-]+)(?:[ \t][^\n]*)?$/);
  return match !== null && commands.some((command) => command.name === match[1]);
}

// Whether the text before the cursor is partway through a command name. Commands only work at the start of a message, so only the start of the first line counts
export function isCommandPrefix(row: number, textBeforeCursor: string): boolean {
  return row === 0 && /^\/[\w:.-]*$/.test(textBeforeCursor);
}

const META_LENGTH = 20;

// ACE completion candidates
export function commandCompletions(commands: SlashCommand[]) {
  return commands.map((command, index) => ({
    caption: `/${command.name}`,
    // Include the space so the argument can be typed right after
    value: `/${command.name} `,
    // Shown on the right of the candidate. Long text cuts off the name, so truncate it
    meta: command.argumentHint.length > META_LENGTH ? `${command.argumentHint.slice(0, META_LENGTH - 1)}…` : command.argumentHint,
    docText: command.description,
    // Candidates with the same filter score are ordered as passed in (chat tab commands, then the agent's reported order)
    score: commands.length - index,
  }));
}
