import { askEntryId, type ReaderTab } from "@overlord/core/dock/readers";
import { createListeners } from "@/lib/listeners";

/**
 * Requests to show one entry in a reader tab of the dock, from places outside it: a pop-up, the notification centre,
 * the home strip, the Tasks page, a task's chip and menu. Each names an ask or a blocker; the mounted `DockProvider`
 * takes the request (`takeReaderRequest`) and opens that tab at the entry's reader, the one place it is answered or
 * cleared. A request posted while no provider is mounted waits for the next one.
 */
export type ReaderRequest = {
  readonly tab: ReaderTab;
  /** The entry id (`askEntryId`, or a blocker's own id). */
  readonly item: string;
  /** Rises with every request, so the same entry asked for twice is two requests. */
  readonly seq: number;
};

let last: ReaderRequest | null = null;
let taken = 0;
const listeners = createListeners();

function post(tab: ReaderTab, item: string): void {
  last = { item, seq: (last?.seq ?? 0) + 1, tab };
  listeners.notify();
}

/** Opens the Questions tab at ask `id`'s reader. */
export function openQuestionsAt(id: number): void {
  post("questions", askEntryId(id));
}

/** Opens the Blockers tab at blocker `id`'s reader (`BlockerJson.id`). */
export function openBlockerAt(id: string): void {
  post("blockers", id);
}

/** The last request posted, taken or not; null before the first. */
export function getReaderRequest(): ReaderRequest | null {
  return last;
}

/** The request not yet taken, marked taken; null when there is none. Only the mounted `DockProvider` calls it. */
export function takeReaderRequest(): ReaderRequest | null {
  if (last === null || last.seq <= taken) {
    return null;
  }
  taken = last.seq;
  return last;
}

/** Calls `listener` on every request posted; returns its removal. */
export const subscribeReaderRequests = listeners.subscribe;
