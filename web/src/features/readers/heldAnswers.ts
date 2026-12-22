/**
 * The Undo hold of an answer. overlordd has no un-answer endpoint, so "Undo while not delivered" is kept on this side:
 * answers take turns in the work slot's single Undo bar. Each gets `ANSWER_HOLD_MS` once shown; until dispatch, Undo
 * drops its send and brings the entry back.
 */

import type { ReaderTab } from "@overlord/core/dock/readers";
import { useSyncExternalStore } from "react";
import { notifications, postNotice } from "@/lib/notify";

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
type HeldAnswer = {
  readonly tab: ReaderTab;
  readonly id: string;
  readonly label: string;
  readonly send: () => Promise<unknown>;
};

type ActiveHold = {
  readonly answer: HeldAnswer;
  readonly noticeId: number;
  readonly timer: number;
};

const queued: HeldAnswer[] = [];
let active: ActiveHold | null = null;
let stopWatching: (() => void) | null = null;
let noticeSerial = 0;

const keyOf = (tab: ReaderTab, id: string) => `${tab}\u0000${id}`;

function publish(next: Snapshot): void {
  snapshot = next;
  for (const listener of listeners) {
    listener();
  }
}

function release({ tab, id }: HeldAnswer, reason?: string): void {
  if (!snapshot.held[tab].has(id)) {
    return;
  }
  const held = new Set(snapshot.held[tab]);
  held.delete(id);
  let failures = snapshot.failures;
  if (reason !== undefined) {
    const next = new Map(failures);
    next.set(keyOf(tab, id), reason);
    failures = next;
  }
  publish({ failures, held: { ...snapshot.held, [tab]: held } });
}

function failureText(error: unknown): string {
  return error instanceof Error && error.message !== ""
    ? error.message
    : "The answer was not sent.";
}

async function deliverAnswer(answer: HeldAnswer): Promise<void> {
  try {
    await answer.send();
  } catch (error) {
    release(answer, failureText(error));
    return;
  }
  release(answer);
}

function finish(hold: ActiveHold, outcome: "accept" | "cancel" | "expire"): void {
  active = null;
  clearTimeout(hold.timer);
  if (outcome === "cancel") {
    release(hold.answer);
    notifications.remove(hold.noticeId);
  } else {
    void deliverAnswer(hold.answer);
    if (outcome === "expire") {
      notifications.dismiss(hold.noticeId);
    }
  }
  offerUndo();
}

/** Take a turn only when the work slot is free. Do not start a deadline while the answer is queued. */
function offerUndo(): void {
  const { entries } = notifications.snapshot();
  const undo = entries.find((entry) => entry.placement === "undo" && entry.live);
  const hold = active;
  if (hold !== null) {
    const current = entries.find((entry) => entry.id === hold.noticeId);
    if (current === undefined || (undo !== undefined && undo.id !== current.id)) {
      finish(hold, "cancel");
    } else if (!current.live) {
      // Dismiss (×, swipe or the UI's deadline) keeps the notice in history without replacing it.
      finish(hold, "accept");
    }
    return;
  }
  const answer = queued[0];
  if (answer === undefined) {
    stopWatching?.();
    stopWatching = null;
    return;
  }
  if (undo !== undefined) {
    return;
  }
  const { tab, label } = answer;
  const expiresAt = Date.now() + ANSWER_HOLD_MS;
  const noticeId = postNotice({
    area: AREA[tab],
    body: label,
    key: `held:${expiresAt}:${noticeSerial++}`,
    kind: "success",
    title: "Sent",
    undo: {
      expiresAt,
      ms: ANSWER_HOLD_MS,
      run: () => {
        if (active?.answer === answer && Date.now() < expiresAt) {
          finish(active, "cancel");
        }
      },
    },
  });
  const timer = window.setTimeout(
    () => {
      if (active?.answer === answer) {
        finish(active, "expire");
      }
    },
    Math.max(0, expiresAt - Date.now()),
  );
  // Posting notifies the watcher synchronously: keep the queue nonempty until the active hold exists.
  queued.shift();
  active = { answer, noticeId, timer };
}

/** Hides the entry and queues its own Undo turn. Refused sends restore it with the reason. */
export function holdAnswer(answer: HeldAnswer): void {
  const { tab, id } = answer;
  if (snapshot.held[tab].has(id)) {
    return;
  }
  const key = keyOf(tab, id);
  let failures = snapshot.failures;
  if (failures.has(key)) {
    const next = new Map(failures);
    next.delete(key);
    failures = next;
  }
  const held = new Set(snapshot.held[tab]);
  held.add(id);
  queued.push(answer);
  publish({ failures, held: { ...snapshot.held, [tab]: held } });
  stopWatching ??= notifications.subscribe(offerUndo);
  offerUndo();
}

/** Drops undelivered answers for one reader tab, or both when their dock closes. */
export function cancelHeldAnswers(tab?: ReaderTab): void {
  for (let at = queued.length - 1; at >= 0; at -= 1) {
    const answer = queued[at];
    if (answer !== undefined && (tab === undefined || answer.tab === tab)) {
      queued.splice(at, 1);
      release(answer);
    }
  }
  if (active !== null && (tab === undefined || active.answer.tab === tab)) {
    finish(active, "cancel");
  } else {
    offerUndo();
  }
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
  stopWatching?.();
  stopWatching = null;
  queued.length = 0;
  if (active !== null) {
    clearTimeout(active.timer);
    notifications.remove(active.noticeId);
    active = null;
  }
  publish({ failures: new Map(), held: { blockers: NONE, questions: NONE } });
}
