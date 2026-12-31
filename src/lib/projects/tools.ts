// The app's tools for the main session of a project tab. The engine runs them inside the page (hostTools),
// so the records are written by the app, which knows the session ID, not by the model
import type { HostToolResult, HostToolSpec, HostTools } from '$ai-chat/types.ts';
import type { ChatAgent } from '$lib/tab-spec';

// Claude: the MCP server name (tools are mcp__beckwell_projects__<tool>). Codex: the tool namespace.
// The start options allow this server without a permission prompt, so the name must not be one a user would give their own server
export const PROJECT_TOOL_SERVER = 'beckwell_projects';

export type SessionRef = { agent: ChatAgent; sessionId: string };

export type ProjectToolsContext = {
  invoke: (command: string, args: Record<string, unknown>) => Promise<unknown>;
  // The session calling the tool. null while its ID is not known
  session: () => SessionRef | null;
  now?: () => Date;
};

const text = (description: string) => ({ type: 'string', description });

const TOOLS: HostToolSpec[] = [
  {
    name: 'search_projects',
    description: 'Search the records of past and current projects by words in their title and summary. An empty query lists the latest ones.',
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
  const json = (value: unknown): HostToolResult => ({ content: [{ type: 'text', text: JSON.stringify(value, null, 2) }] });
  return {
    name: PROJECT_TOOL_SERVER,
    description: 'Tools of the Beckwell app for keeping records of projects',
    tools: TOOLS,
    async call(tool, args) {
      switch (tool) {
        case 'search_projects':
          return json(await context.invoke('project_search', { query: required(args, 'query') }));
        case 'create_project':
          return json(
            await context.invoke('project_create', {
              topic: required(args, 'topic'),
              title: required(args, 'title'),
              session: context.session(),
              now: now(),
            }),
          );
        case 'update_summary':
          return json(
            await context.invoke('project_update_summary', {
              project: required(args, 'project'),
              update: {
                summary: required(args, 'summary'),
                status: args.status === undefined || args.status === null ? null : required(args, 'status'),
                replaceEdited: args.replace_edited === true,
              },
              session: context.session(),
              now: now(),
            }),
          );
        default:
          throw new Error(`Unknown tool: ${tool}`);
      }
    },
  };
}
