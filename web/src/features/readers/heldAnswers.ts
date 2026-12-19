/**
 * The Undo hold of an answer. overlordd has no un-answer endpoint, so "Undo while not delivered" is kept on this side:
 * an answer is not sent at once but held for `ANSWER_HOLD_MS`, its entry hidden meanwhile, and a "Sent" notice offers
 * Undo for the same window. Undo drops the send and brings the entry back; the window running out sends it.
 */

import type { ReaderTab } from "@overlord/core/dock/readers";
import { useSyncExternalStore } from "react";
import { postNotice } from "@/lib/notify";

/** How long an answer is held before it is sent, and how long its Undo is offered. */
export const ANSWER_HOLD_MS = 5000;

const AREA: Readonly<Record<ReaderTab, string>> = { blockers: "Blockers", questions: "Questions" };

const NONE: ReadonlySet<string> = new Set();

type Snapshot = {
  readonly held: Readonly<Record<ReaderTab, ReadonlySet<string>>>;
  /** Failure texts by `${tab}\u0000${id}`. */
  readonly failures: ReadonlyMap<string, string>;
};

let snapshot: Snapshot = { failures: new Map(), held: { blockers: NONE, questions: NONE } };
const listeners = new Set<() => void>();
/** The send timers still running, by `${tab}\u0000${id}`. */
const timers = new Map<string, ReturnType<typeof setTimeout>>();

const keyOf = (tab: ReaderTab, id: string) => `${tab}\u0000${id}`;

function publish(next: Snapshot): void {
  snapshot = next;
  for (const listener of listeners) {
    listener();
  }
}

function setHeld(tab: ReaderTab, id: string, held: boolean): void {
  const was = snapshot.held[tab];
  if (was.has(id) === held) {
    return;
  }
  const next = new Set(was);
  if (held) {
    next.add(id);
  } else {
    next.delete(id);
  }
  publish({ ...snapshot, held: { ...snapshot.held, [tab]: next } });
}

function setFailure(tab: ReaderTab, id: string, text: string | null): void {
  const key = keyOf(tab, id);
  if ((snapshot.failures.get(key) ?? null) === text) {
    return;
  }
  const next = new Map(snapshot.failures);
  if (text === null) {
    next.delete(key);
  } else {
    next.set(key, text);
  }
  publish({ ...snapshot, failures: next });
}

function failureText(error: unknown): string {
  return error instanceof Error && error.message !== ""
    ? error.message
    : "The answer was not sent.";
}

/**
 * Hides entry `id` of `tab` at once, posts a "Sent" notice with Undo (`ANSWER_HOLD_MS`), and runs `send` when the
 * window passes without Undo. A send that rejects brings the entry back and records its failure
 * (`useHeldFailure`). Holding an id again clears its earlier failure and restarts its window.
 */
export function holdAnswer(input: {
  readonly tab: ReaderTab;
  readonly id: string;
  readonly label: string;
  readonly send: () => Promise<unknown>;
}): void {
  const { tab, id, label, send } = input;
  const key = keyOf(tab, id);
  clearTimeout(timers.get(key));
  setFailure(tab, id, null);
  setHeld(tab, id, true);
  timers.set(
    key,
    setTimeout(() => {
      timers.delete(key);
      send().then(
        () => setHeld(tab, id, false),
        (error: unknown) => {
          setFailure(tab, id, failureText(error));
          setHeld(tab, id, false);
        },
      );
    }, ANSWER_HOLD_MS),
  );
  postNotice({
    area: AREA[tab],
    body: label,
    key: `held:${key}:${Date.now()}`,
    kind: "success",
    title: "Sent",
    undo: {
      ms: ANSWER_HOLD_MS,
      run: () => {
        if (timers.has(key)) {
          clearTimeout(timers.get(key));
          timers.delete(key);
          setHeld(tab, id, false);
        }
      },
    },
  });
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/** The ids of `tab` whose answer is held or in flight: the frame leaves them out of its entries. */
export function useHeldIds(tab: ReaderTab): ReadonlySet<string> {
  return useSyncExternalStore(
    subscribe,
    () => snapshot.held[tab],
    () => NONE,
  );
}

/** Why the last send of entry `id` failed, null when it did not; cleared by the next hold of that id. */
export function useHeldFailure(tab: ReaderTab, id: string): string | null {
  return useSyncExternalStore(
    subscribe,
    () => snapshot.failures.get(keyOf(tab, id)) ?? null,
    () => null,
  );
}

/** Forgets every hold, timer and failure: for tests, which share this module's state. */
export function resetHeldAnswers(): void {
  for (const timer of timers.values()) {
    clearTimeout(timer);
  }
  timers.clear();
  publish({ failures: new Map(), held: { blockers: NONE, questions: NONE } });
}
