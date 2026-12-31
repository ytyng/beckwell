// The app's tools for the main session of a project tab. The engine runs them inside the page (hostTools),
// so the records are written by the app, which knows the session ID, not by the model
import type { HostToolSpec, HostTools } from '$ai-chat/types.ts';
import { CHAT_AGENTS, isChatAgent, type ChatAgent } from '$lib/tab-spec';
import type { SubagentTools } from './subagents';

// Claude: the MCP server name (tools are mcp__beckwell_projects__<tool>). Codex: the tool namespace.
// The start options allow this server without a permission prompt, so the name must not be one a user would give their own server
export const PROJECT_TOOL_SERVER = 'beckwell_projects';

export type SessionRef = { agent: ChatAgent; sessionId: string };

export type ProjectToolsContext = {
  invoke: (command: string, args: Record<string, unknown>) => Promise<unknown>;
  // The session calling the tool. null while its ID is not known
  session: () => SessionRef | null;
  // A call that named a project succeeded (the file explorer shows that one)
  onProject?: (project: string) => void;
  // Absent where sub-agents cannot be opened
  subagents?: SubagentTools;
  now?: () => Date;
};

const text = (description: string) => ({ type: 'string', description });

const TOOLS: HostToolSpec[] = [
  {
    name: 'search_projects',
    description: 'Search the records of past and current projects by words in their title and summary. An empty query lists the latest ones. Records of the user\'s other machines are included if they share an index.',
    inputSchema: { type: 'object', properties: { query: text('Words to look for, separated by spaces') }, required: ['query'] },
  },
  {
    name: 'create_project',
    description: 'Create the record folder of a new project and return its name and path.',
    inputSchema: {
      type: 'object',
      properties: {
        topic: text('A short topic for the folder name, 2 to 5 words, e.g. "login cookie expiry"'),
        title: text('The title, in the language of the user'),
      },
      required: ['topic', 'title'],
    },
  },
  {
    name: 'update_summary',
    description: 'Replace the summary (PROJECT.md) of a project.',
    inputSchema: {
      type: 'object',
      properties: {
        project: text('The project name returned by create_project or search_projects'),
        summary: text('The whole summary in Markdown, in the language of the user'),
        status: { type: 'string', enum: ['active', 'done'], description: 'Set it when the work is finished or taken up again' },
        replace_edited: { type: 'boolean', description: 'Replace PROJECT.md even though it was edited by someone else. Only after reading it and carrying the edits over' },
      },
      required: ['project', 'summary'],
    },
  },
];

const SUBAGENT = text('The sub-agent name returned by start_subagent or list_subagents');

const SUBAGENT_TOOLS: HostToolSpec[] = [
  {
    name: 'start_subagent',
    description: 'Start another agent in its own tab for a part of the work, in the folder where that work is. Returns at once; its report arrives as a message when it ends its turn.',
    inputSchema: {
      type: 'object',
      properties: {
        project: text('The project name'),
        agent: { type: 'string', enum: CHAT_AGENTS, description: 'claude: Claude Code, codex: Codex, opencode: OpenCode' },
        title: text('A short title for its tab'),
        prompt: text('The task. It knows nothing of this conversation, so give the goal, the background, what to check and what to report'),
        cwd: text('The absolute path of the repository or folder to work in. The project folder when omitted'),
        read_only: { type: 'boolean', description: 'The task changes no file (research, review). Several of these can work in the same repository' },
      },
      required: ['project', 'agent', 'title', 'prompt'],
    },
  },
  {
    name: 'send_to_subagent',
    description: 'Send a further instruction to a sub-agent. It continues in the same conversation.',
    inputSchema: { type: 'object', properties: { subagent: SUBAGENT, message: text('The instruction') }, required: ['subagent', 'message'] },
  },
  {
    name: 'read_subagent',
    description: 'Read the state of a sub-agent and the whole report of its last turn.',
    inputSchema: { type: 'object', properties: { subagent: SUBAGENT }, required: ['subagent'] },
  },
  {
    name: 'list_subagents',
    description: 'List the sub-agents of a project and whether they are working, idle, waiting for the user, or closed.',
    inputSchema: { type: 'object', properties: { project: text('The project name') }, required: ['project'] },
  },
  {
    name: 'stop_subagent',
    description: 'Stop the current turn of a sub-agent. Its tab and conversation stay.',
    inputSchema: { type: 'object', properties: { subagent: SUBAGENT }, required: ['subagent'] },
  },
];

/** Local time with its offset, e.g. 2026-12-31T09:05:00+09:00 (the folder name uses the local date) */
export function localIsoTime(date: Date): string {
  const pad = (value: number) => String(Math.trunc(value)).padStart(2, '0');
  const offset = -date.getTimezoneOffset();
  const day = `${String(date.getFullYear()).padStart(4, '0')}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`;
  const time = `${pad(date.getHours())}:${pad(date.getMinutes())}:${pad(date.getSeconds())}`;
  return `${day}T${time}${offset < 0 ? '-' : '+'}${pad(Math.abs(offset) / 60)}:${pad(Math.abs(offset) % 60)}`;
}

// The arguments come from a model, so their types are not certain. The error is shown to it
function required(args: Record<string, unknown>, name: string): string {
  const value = args[name];
  if (typeof value !== 'string') throw new Error(`${name} must be a string`);
  return value;
}

export function createProjectTools(context: ProjectToolsContext): HostTools {
  const now = () => localIsoTime(context.now?.() ?? new Date());
  const { subagents } = context;
  return {
    name: PROJECT_TOOL_SERVER,
    description: 'Tools of the Beckwell app for keeping records of projects and handing work to sub-agents',
    tools: context.subagents ? [...TOOLS, ...SUBAGENT_TOOLS] : TOOLS,
    async call(tool, args) {
      const result = await run(tool, args);
      const project = tool === 'create_project' ? (result as { project?: unknown }).project : args.project;
      if (typeof project === 'string') context.onProject?.(project);
      return { content: [{ type: 'text', text: JSON.stringify(result, null, 2) }] };
    },
  };

  async function run(tool: string, args: Record<string, unknown>): Promise<unknown> {
    switch (tool) {
      case 'search_projects':
        return context.invoke('project_search', { query: required(args, 'query') });
      case 'create_project':
        return context.invoke('project_create', {
          topic: required(args, 'topic'),
          title: required(args, 'title'),
          session: context.session(),
          now: now(),
        });
      case 'update_summary':
        return context.invoke('project_update_summary', {
          project: required(args, 'project'),
          update: {
            summary: required(args, 'summary'),
            status: args.status === undefined || args.status === null ? null : required(args, 'status'),
            replaceEdited: args.replace_edited === true,
          },
          session: context.session(),
          now: now(),
        });
      case 'start_subagent': {
        if (!subagents) break;
        const agent = args.agent;
        if (!isChatAgent(agent)) throw new Error(`agent must be one of ${CHAT_AGENTS.join(', ')}`);
        return subagents.start({
          project: required(args, 'project'),
          agent,
          title: required(args, 'title'),
          prompt: required(args, 'prompt'),
          cwd: args.cwd === undefined || args.cwd === null ? null : required(args, 'cwd'),
          readOnly: args.read_only === true,
        });
      }
      case 'send_to_subagent':
        if (!subagents) break;
        return subagents.send(required(args, 'subagent'), required(args, 'message'));
      case 'read_subagent':
        if (!subagents) break;
        return subagents.read(required(args, 'subagent'));
      case 'list_subagents':
        if (!subagents) break;
        return subagents.list(required(args, 'project'));
      case 'stop_subagent':
        if (!subagents) break;
        return subagents.stop(required(args, 'subagent'));
    }
    throw new Error(`Unknown tool: ${tool}`);
  }
}
