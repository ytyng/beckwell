// A queue holding instructions sent while waiting for a reply. Each time the agent can accept input, the oldest one is sent, one at a time.
// Until sent, they can be edited in the textarea on screen

export type QueuedMessage = { id: number; text: string };

let nextId = 0;

export function createQueued(text: string): QueuedMessage {
  return { id: ++nextId, text };
}

// Separator used when merging several instructions into one
export const MERGE_SEPARATOR = '\n\n';

// Append the index-th instruction to the end of the one above and remove it (the ↑+ button). The first has nothing to merge into, so do nothing
export function mergeUp(queue: QueuedMessage[], index: number): boolean {
  if (index <= 0 || index >= queue.length) return false;
  const above = queue[index - 1];
  const text = queue[index].text;
  above.text = above.text && text ? `${above.text}${MERGE_SEPARATOR}${text}` : above.text || text;
  queue.splice(index, 1);
  return true;
}

// Take the next instruction to send from the queue. Instructions that were emptied are dropped instead of sent. null if there is nothing to send
export function takeNext(queue: QueuedMessage[]): string | null {
  while (queue.length > 0) {
    const text = queue.shift()!.text.trim();
    if (text) return text;
  }
  return null;
}

// Whether the head of the queue may be sent. held marks that, after Stop / Restart, nothing is sent until the user presses Resume.
// responded is whether any output has arrived from the current process. Claude becomes ready as soon as the app has written its first request to it, so
// without checking this, when it cannot start (no claude, ssh cannot connect), an instruction that will never arrive would be taken off the queue and lost
export type DispatchState = {
  queued: number;
  held: boolean;
  busy: boolean;
  ready: boolean;
  responded: boolean;
  running: boolean;
  starting: boolean;
};

export function canDispatch(state: DispatchState): boolean {
  return state.queued > 0 && !state.held && !state.busy && state.ready && state.responded && state.running && !state.starting;
}

// Height of the textarea (in lines). Most instructions are one line, so start small, and stop long ones at 6 lines and scroll
export function rowsFor(text: string): number {
  return Math.min(6, Math.max(1, text.split('\n').length));
}
