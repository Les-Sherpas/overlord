/**
 * The Undo hold of an answer. overlordd has no un-answer endpoint, so "Undo while not delivered" is kept on this side:
 * each answer takes a timed turn, using the work slot's Undo bar when free or the dock's shared footer otherwise.
 * Until dispatch, Undo drops the send and brings the entry back.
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
  readonly local: HeldAnswer | null;
};

let snapshot: Snapshot = {
  failures: new Map(),
  held: { blockers: NONE, questions: NONE },
  local: null,
};
const listeners = new Set<() => void>();
type HeldAnswer = {
  readonly tab: ReaderTab;
  readonly id: string;
  readonly label: string;
  readonly send: () => Promise<unknown>;
  /** A submitted Clear is not abandoned when its dock closes; only Undo cancels it in the current workspace. */
  readonly surviveDockClose?: boolean;
  readonly undoTitle?: string;
};

type ActiveHold = {
  readonly answer: HeldAnswer;
  readonly expiresAt: number;
  noticeId: number | null;
  readonly timer: number;
};

const queued: HeldAnswer[] = [];
let active: ActiveHold | null = null;
let stopWatching: (() => void) | null = null;
let noticeSerial = 0;
let posting = false;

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
  publish({ ...snapshot, failures, held: { ...snapshot.held, [tab]: held } });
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

function localHold(answer: HeldAnswer | null): void {
  if (snapshot.local !== answer) {
    publish({ ...snapshot, local: answer });
  }
}

function finish(hold: ActiveHold, outcome: "accept" | "cancel" | "expire"): void {
  active = null;
  clearTimeout(hold.timer);
  localHold(null);
  if (outcome === "cancel") {
    release(hold.answer);
    if (hold.noticeId !== null) {
      notifications.remove(hold.noticeId);
    }
  } else {
    void deliverAnswer(hold.answer);
    if (outcome === "expire" && hold.noticeId !== null) {
      notifications.dismiss(hold.noticeId);
    }
  }
  offerUndo();
}

/** Synchronize placement without changing the head's original deadline. Posting calls the watcher synchronously. */
function offerUndo(): void {
  if (posting) {
    return;
  }
  if (active === null) {
    const answer = queued.shift();
    if (answer === undefined) {
      stopWatching?.();
      stopWatching = null;
      return;
    }
    active = {
      answer,
      expiresAt: Date.now() + ANSWER_HOLD_MS,
      noticeId: null,
      timer: window.setTimeout(() => {
        if (active?.answer === answer) {
          finish(active, "expire");
        }
      }, ANSWER_HOLD_MS),
    };
  }
  const hold = active;
  const { entries } = notifications.snapshot();
  const undo = entries.find((entry) => entry.placement === "undo" && entry.live);
  if (hold.noticeId !== null) {
    if (undo?.id === hold.noticeId) {
      return;
    }
    // A replacement transfers this hold to the dock footer; an explicit dismiss lets the answer stand.
    if (undo === undefined) {
      const current = entries.find((entry) => entry.id === hold.noticeId);
      finish(hold, current === undefined ? "cancel" : "accept");
      return;
    }
    const displaced = hold.noticeId;
    hold.noticeId = null;
    notifications.remove(displaced);
  }
  if (undo !== undefined) {
    localHold(hold.answer);
    return;
  }
  const { expiresAt } = hold;
  const ms = expiresAt - Date.now();
  if (ms <= 0) {
    finish(hold, "expire");
    return;
  }
  const { tab, label } = hold.answer;
  posting = true;
  try {
    hold.noticeId = postNotice({
      area: AREA[tab],
      body: label,
      key: `held:${expiresAt}:${noticeSerial++}`,
      kind: "success",
      title: hold.answer.undoTitle ?? "Sent",
      undo: {
        expiresAt,
        ms,
        run: () => {
          if (active === hold && Date.now() < expiresAt) {
            finish(hold, "cancel");
          }
        },
      },
    });
  } finally {
    posting = false;
  }
  localHold(null);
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
  publish({ ...snapshot, failures, held: { ...snapshot.held, [tab]: held } });
  stopWatching ??= notifications.subscribe(offerUndo);
  offerUndo();
}

/** Drop any undelivered answer on workspace disposal, or the dock-owned answers when their surface closes. */
export function cancelHeldAnswers(scope: "workspace" | "dock" | ReaderTab): void {
  const cancels = (answer: HeldAnswer) =>
    scope === "workspace" ||
    (!answer.surviveDockClose && (scope === "dock" || answer.tab === scope));
  for (let at = queued.length - 1; at >= 0; at -= 1) {
    const answer = queued[at];
    if (answer !== undefined && cancels(answer)) {
      queued.splice(at, 1);
      release(answer);
    }
  }
  if (active !== null && cancels(active.answer)) {
    finish(active, "cancel");
  } else {
    offerUndo();
  }
}

export function useLocalHeldAnswer(): HeldAnswer | null {
  return useSyncExternalStore(
    subscribe,
    () => snapshot.local,
    () => null,
  );
}

export function resolveLocalHeldAnswer(answer: HeldAnswer, outcome: "accept" | "cancel"): void {
  if (active?.answer === answer && snapshot.local === answer && Date.now() < active.expiresAt) {
    finish(active, outcome);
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
    if (active.noticeId !== null) {
      notifications.remove(active.noticeId);
    }
    active = null;
  }
  publish({ failures: new Map(), held: { blockers: NONE, questions: NONE }, local: null });
}
