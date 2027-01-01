// A queue holding instructions sent while waiting for a reply. Each time the agent can accept input, the oldest one is sent, one at a time.
// Until sent, they can be edited in the textarea on screen

// Why a message is not sent by itself: it was already queued when the user pressed Stop or restarted the agent, it was written for the time
// after an app-side command (/plan etc.) or a sandbox switch that then failed, it was made while reopening the tabs of the last run, or
// nothing could be written to the agent
export type HoldReason = 'stop' | 'restart' | 'command' | 'sandbox' | 'reopened' | 'write';

// fromApp: a sub-agent's report or an instruction of the main session, not something the user typed
// yields: it was held, and what the user or the app adds goes before it, also once the user's next message has released it
export type QueuedMessage = { id: number; text: string; held: HoldReason | null; yields: boolean; fromApp: boolean };

let nextId = 0;

export function createQueued(text: string, held: HoldReason | null = null, fromApp = false): QueuedMessage {
  return { id: ++nextId, text, held, yields: held !== null, fromApp };
}

// The queue is kept in the order of sending: what was never held, what was released by a message of the user, what is held
const rank = (entry: QueuedMessage) => (entry.held ? 2 : entry.yields ? 1 : 0);

export function addQueued(queue: QueuedMessage[], entry: QueuedMessage) {
  const index = queue.findIndex((other) => rank(other) > rank(entry));
  queue.splice(index < 0 ? queue.length : index, 0, entry);
}

// Holds what is in the queue now. What is added later is not held, so nothing new waits for an old Stop
export function holdQueued(queue: QueuedMessage[], reason: HoldReason) {
  for (const entry of queue) {
    // The app's messages do not assume that the user's command worked
    if (entry.fromApp && (reason === 'command' || reason === 'sandbox')) continue;
    entry.held ??= reason;
    entry.yields = true;
  }
  const sorted = [...queue].sort((a, b) => rank(a) - rank(b));
  if (sorted.some((entry, index) => entry !== queue[index])) queue.splice(0, queue.length, ...sorted);
}

// For the user's next message, which goes first: it may correct what was held. What was held follows it and the ones after it
export function releaseBehind(queue: QueuedMessage[]) {
  for (const entry of queue) entry.held = null;
}

// For Resume: everything goes out as it stands, and what is added later goes after it
export function resumeQueued(queue: QueuedMessage[]) {
  for (const entry of queue) Object.assign(entry, { held: null, yields: false });
}

export function hasSendable(queue: QueuedMessage[]): boolean {
  return queue.some((entry) => !entry.held);
}

// Whether a new message has to wait behind something
export function hasEarlier(queue: QueuedMessage[]): boolean {
  return queue.some((entry) => rank(entry) === 0);
}

// Separator used when merging several instructions into one
export const MERGE_SEPARATOR = '\n\n';

// Append the index-th instruction to the end of the one above and remove it (the ↑+ button). The first has nothing to merge into, so do nothing
export function mergeUp(queue: QueuedMessage[], index: number): boolean {
  if (index <= 0 || index >= queue.length) return false;
  const above = queue[index - 1];
  const text = queue[index].text;
  above.text = above.text && text ? `${above.text}${MERGE_SEPARATOR}${text}` : above.text || text;
  // What was held must not go out by being merged into something that is not
  if (queue[index].held) {
    above.held ??= queue[index].held;
    above.yields = true;
  }
  above.fromApp &&= queue[index].fromApp;
  queue.splice(index, 1);
  return true;
}

// Take the next instruction to send from the queue, going past the held ones. Instructions that were emptied are dropped instead of sent. null if there is nothing to send.
// newComing: a new message of the user is about to be added, so what yields to it has to wait
export function takeNext(queue: QueuedMessage[], newComing = false): string | null {
  for (;;) {
    const index = queue.findIndex((entry) => (newComing ? rank(entry) === 0 : !entry.held));
    if (index < 0) return null;
    const text = queue.splice(index, 1)[0].text.trim();
    if (text) return text;
  }
}

// responded is whether any output has arrived from the current process. Claude becomes ready as soon as the app has written its first request to it, so
// without checking this, when it cannot start (no claude, ssh cannot connect), an instruction that will never arrive would be taken off the queue and lost
export type DispatchState = {
  running: boolean;
  starting: boolean;
  ready: boolean;
  responded: boolean;
  // The session is being moved to another target
  moving: boolean;
  // A permission request or a question is open. A turn the agent began by itself can ask while it is not busy
  waitingForInput: boolean;
  // The list opened by /resume is shown or being read: another session may be chosen
  choosingSession: boolean;
  // A reply, an app-side command or a sandbox switch is going on
  busy: boolean;
};

export type Pause = 'starting' | 'stopped' | 'moving' | 'answer' | 'sessions' | 'busy';

// Why nothing can be sent now. null: what is not held goes out
export function pauseOf(state: DispatchState): Pause | null {
  if (state.starting) return 'starting';
  if (!state.running) return 'stopped';
  if (!state.ready || !state.responded) return 'starting';
  if (state.moving) return 'moving';
  if (state.waitingForInput) return 'answer';
  if (state.choosingSession) return 'sessions';
  return state.busy ? 'busy' : null;
}

const PAUSE_TEXT: Record<Pause, string> = {
  starting: 'waiting for the agent to start',
  stopped: 'waiting: the agent is not running',
  moving: 'waiting for the move to finish',
  answer: 'waiting for your answer in the conversation',
  sessions: 'waiting while the session list is open. Choose a session, or press Resume to go on without one',
  busy: 'sent in order when the agent is idle',
};

export const pauseText = (pause: Pause | null) => PAUSE_TEXT[pause ?? 'busy'];

export const HOLD_TEXT: Record<HoldReason, string> = {
  stop: 'held: queued before Stop',
  restart: 'held: queued before the restart',
  command: 'held: the command before it failed',
  sandbox: 'held: the sandbox was not switched',
  reopened: 'held: made when Beckwell was reopened',
  write: 'held: the agent could not be reached',
};

// Height of the textarea (in lines). Most instructions are one line, so start small, and stop long ones at 6 lines and scroll
export function rowsFor(text: string): number {
  return Math.min(6, Math.max(1, text.split('\n').length));
}
