/**
 * The notification store and its rules (proposal C, "the inbox", docs/design/notifications/README.md): pure, no DOM,
 * no timers. Everything lands in the centre, grouped by session and ticket; only a failure the owner caused and a
 * decision waiting on them pop up, one at a time. A success the owner caused is a short receipt and is not kept; an
 * action that can be undone shows its Undo bar for its window; work in flight is a progress line where the work is.
 * The view (web/src/features/notify) draws each placement and owns the countdowns; it calls back `dismiss` or `remove`
 * when one runs out. The rules are pinned by `notify.test.ts`.
 */

import type { StringStore } from "../stringStore";
import { notifyText } from "./notify.i18n";

export type NoticeKind = "success" | "info" | "warning" | "error" | "loading" | "decision";

/** Who caused it: the owner's own click, the app itself, or an agent session. */
export type NoticeCause = "you" | "system" | "agent";

export type NoticeButton = { readonly label: string; readonly run: () => void };

export type Notice = {
  readonly kind: NoticeKind;
  /** One line; the view cuts it with an ellipsis, the full text stays in the accessible name and the centre. */
  readonly title: string;
  /** At most two lines of plain words. */
  readonly body?: string;
  /** `body` is a command: one monospace line. */
  readonly mono?: boolean;
  /** The raw text (overlordd's reason, a command, a stack): never in the body, behind Details with a Copy button. */
  readonly details?: string;
  readonly action?: NoticeButton;
  readonly secondary?: NoticeButton;
  /** Offered for `ms` (Infinity: until dismissed); `label` defaults to "Undo". */
  readonly undo?: { readonly label?: string; readonly run: () => void; readonly ms: number };
  /** The same key within `REPEAT_MS` (without one: the same kind, area, title and body) is the same notification again: one row with ×N. */
  readonly key?: string;
  readonly cause: NoticeCause;
  /** What part of the app it is about ("Account", "Files"): the pop-up's kind line names it. */
  readonly area: string;
  /** The session and ticket it belongs to: the centre groups by them. */
  readonly session?: string;
  readonly ticket?: string;
};

/** Where a notice shows. Everything but a receipt is also kept in the centre. */
export type Placement = "pop" | "undo" | "receipt" | "progress" | "centre";

/** The key a repeat is recognised by: the notice's own, else what it says and where. */
function sameKey(a: Notice, b: Notice): boolean {
  const said = (n: Notice) => n.key ?? `${n.kind}\n${n.area}\n${n.title}\n${n.body ?? ""}`;
  return said(a) === said(b);
}

/** A repeat of the same key within this window is merged into one row. */
export const REPEAT_MS = 60_000;
/** How long a receipt shows. */
export const RECEIPT_MS = 1200;
/** The centre keeps this many notifications, newest first. */
export const HISTORY_LIMIT = 100;

/** The kind as a screen reader hears it before the title, and as the centre spells it for one. */
export function kindWord(kind: NoticeKind): string {
  return notifyText(kind);
}

/**
 * Where `notice` goes: a failure the owner caused and a decision pop up; something that can be undone shows its Undo
 * bar; work in flight is a progress line; a success the owner caused is a receipt; everything else waits in the centre.
 */
export function placementOf(notice: Notice): Placement {
  if (notice.kind === "decision" || (notice.kind === "error" && notice.cause === "you")) {
    return "pop";
  }
  if (notice.undo !== undefined) {
    return "undo";
  }
  if (notice.kind === "loading") {
    return "progress";
  }
  if (notice.kind === "success" && notice.cause === "you") {
    return "receipt";
  }
  return "centre";
}

/** The rank when only one thing can show: Needs you > Error > Undo > Warning > Loading > Info > Success. */
export function priorityOf(notice: Notice): number {
  if (notice.kind === "decision") {
    return 6;
  }
  if (notice.kind === "error") {
    return 5;
  }
  if (notice.undo !== undefined) {
    return 4;
  }
  return { info: 1, loading: 2, success: 0, warning: 3 }[notice.kind];
}

export type NoticeEntry = {
  readonly id: number;
  readonly notice: Notice;
  /** When it first arrived, and when it last arrived again (ms). */
  readonly at: number;
  readonly last: number;
  /** How many times it arrived within `REPEAT_MS` of the one before. */
  readonly count: number;
  readonly read: boolean;
  readonly placement: Placement;
  /** On screen in its placement's surface (the pop-up, the Undo bar, the receipt, the progress line). */
  readonly live: boolean;
  /** Bumped by each repeat: the view nudges the pop-up and restarts the countdown. */
  readonly again: number;
};

/** A receipt with nothing to look up later (no Details): it is gone once shown and never kept in the centre. */
export function isFleeting(entry: NoticeEntry): boolean {
  return entry.placement === "receipt" && entry.notice.details === undefined;
}

/** What a screen reader is told, and how urgently; `n` changes with each, so the same words are said again. */
export type Announcement = {
  readonly text: string;
  readonly assertive: boolean;
  readonly n: number;
};

export type NotifyState = {
  /** Newest first. */
  readonly entries: readonly NoticeEntry[];
  /** The ids waiting to pop up, the one showing first. */
  readonly pops: readonly number[];
  /** Bumped when something arrives quietly: the bell tilts once. */
  readonly arrivals: number;
  readonly announcement: Announcement | null;
  /** The centre is on screen: nothing pops up over it; the queue waits. */
  readonly centreOpen: boolean;
};

export type NotifyStore = {
  readonly notify: (notice: Notice) => number;
  /** Changes one in place (loading to its outcome); its placement follows the new kind. An unknown id is ignored. */
  readonly update: (id: number, patch: Partial<Notice>) => void;
  /** Takes it off the screen; the centre keeps it, read. */
  readonly dismiss: (id: number) => void;
  /** Takes it away everywhere (undone, answered, a receipt shown). */
  readonly remove: (id: number) => void;
  /** Takes away every notification of `key` (an ask answered elsewhere, a question that no longer stands). */
  readonly removeByKey: (key: string) => void;
  /** The pop-up showing goes to the back of the queue: "+N more". */
  readonly skip: () => void;
  readonly markRead: (id: number) => void;
  readonly markAllRead: () => void;
  readonly setCentreOpen: (open: boolean) => void;
  /** Forgets every notification: a test's fresh page. */
  readonly clear: () => void;
  readonly snapshot: () => NotifyState;
  readonly subscribe: (listener: () => void) => () => void;
};

const EMPTY: NotifyState = {
  announcement: null,
  arrivals: 0,
  centreOpen: false,
  entries: [],
  pops: [],
};

/** The words announced for `entry` arriving (or arriving again) in its placement; null when its role says it. */
function announcementText(entry: NoticeEntry): { text: string; assertive: boolean } | null {
  const { notice } = entry;
  const times = entry.count > 1 ? notifyText("times", { n: entry.count }) : "";
  switch (entry.placement) {
    case "pop":
      // An error's pop-up is `role=alert`, said as it appears; a decision's `alertdialog` is not, nor is a repeat.
      return notice.kind === "decision" || entry.count > 1
        ? {
            assertive: true,
            text: `${notifyText("kindTitle", { kind: kindWord(notice.kind), title: notice.title })}${times}. ${notice.body ?? ""}`.trim(),
          }
        : null;
    case "undo":
      return {
        assertive: false,
        text: Number.isFinite(notice.undo?.ms)
          ? notifyText("undoFor", {
              n: Math.round((notice.undo?.ms ?? 0) / 1000),
              title: notice.title,
            })
          : notifyText("undo", { title: notice.title }),
      };
    case "receipt":
      return { assertive: false, text: `${notice.title}${times}` };
    case "progress":
      return {
        assertive: false,
        text: notifyText("kindTitle", { kind: kindWord("loading"), title: notice.title }),
      };
    case "centre":
      return { assertive: false, text: notifyText("centre", { title: notice.title }) };
  }
}

/** The queue with `id` placed by rank: before the first lower-ranked one, after its equals (the newest last among them). */
function enqueue(pops: readonly number[], id: number, entries: readonly NoticeEntry[]): number[] {
  const rank = (n: number) => {
    const e = entries.find((x) => x.id === n);
    return e === undefined ? -1 : priorityOf(e.notice);
  };
  const without = pops.filter((n) => n !== id);
  const mine = rank(id);
  const at = without.findIndex((n, i) => i > 0 && rank(n) < mine);
  return at === -1 ? [...without, id] : [...without.slice(0, at), id, ...without.slice(at)];
}

/** A stored entry: its buttons are functions and do not survive a reload, so they are dropped; nothing is on screen. */
function storedOf(entry: NoticeEntry): NoticeEntry {
  const { action: _a, secondary: _s, undo: _u, ...notice } = entry.notice;
  return { ...entry, live: false, notice };
}

/** The entries kept in `raw`; none when it is absent or unreadable. */
function restoreEntries(raw: string | null): readonly NoticeEntry[] {
  if (raw === null) {
    return [];
  }
  try {
    const read: unknown = JSON.parse(raw);
    if (!Array.isArray(read)) {
      return [];
    }
    return read.filter(
      (e): e is NoticeEntry =>
        typeof e === "object" &&
        e !== null &&
        typeof e.id === "number" &&
        typeof e.notice?.title === "string" &&
        typeof e.notice?.kind === "string" &&
        typeof e.placement === "string",
    );
  } catch {
    return [];
  }
}

/**
 * One store of notifications. `now` is the clock; `store` and `storageKey` keep the centre's history across a reload
 * (the tab's session storage in the app), without the buttons, which are functions.
 */
export function createNotifyStore({
  now,
  store,
  storageKey,
}: {
  readonly now: () => number;
  readonly store?: StringStore;
  readonly storageKey?: string;
}): NotifyStore {
  const restored =
    store === undefined || storageKey === undefined ? [] : restoreEntries(store.read(storageKey));
  let state: NotifyState = { ...EMPTY, entries: restored };
  let nextId = restored.reduce((max, e) => Math.max(max, e.id), 0) + 1;
  let announced = 0;
  const listeners = new Set<() => void>();

  const commit = (next: NotifyState) => {
    const kept = next.entries === state.entries;
    state = next;
    if (!kept && store !== undefined && storageKey !== undefined) {
      store.write(
        storageKey,
        JSON.stringify(state.entries.filter((e) => !isFleeting(e)).map(storedOf)),
      );
    }
    for (const listener of listeners) {
      listener();
    }
  };

  const announce = (entry: NoticeEntry): Announcement | null => {
    const said = announcementText(entry);
    if (said === null) {
      return state.announcement;
    }
    announced += 1;
    return { ...said, n: announced };
  };

  /** `entry` put in its placement: on screen there, in the pop-up queue when it pops, the others it replaces gone. */
  const place = (
    entries: readonly NoticeEntry[],
    pops: readonly number[],
    entry: NoticeEntry,
  ): { entries: NoticeEntry[]; pops: number[] } => {
    // One Undo bar and one receipt at a time: a new one takes the place of the last instead of piling up.
    const single = entry.placement === "undo" || entry.placement === "receipt";
    const others = entries
      .filter((e) => e.id !== entry.id)
      .flatMap((e) => {
        if (!single || e.placement !== entry.placement || !e.live) {
          return [e];
        }
        return isFleeting(e) ? [] : [{ ...e, live: false, read: true }];
      });
    const all = [entry, ...others].slice(0, HISTORY_LIMIT);
    const queue =
      entry.placement === "pop" ? enqueue(pops, entry.id, all) : pops.filter((n) => n !== entry.id);
    return { entries: all, pops: queue.filter((n) => all.some((e) => e.id === n)) };
  };

  return {
    clear: () => {
      announced = 0;
      commit({ ...EMPTY, centreOpen: state.centreOpen });
    },
    dismiss: (id) => {
      if (!state.entries.some((e) => e.id === id)) {
        return;
      }
      commit({
        ...state,
        // A receipt is gone once shown; every other notice stays in the centre, read.
        entries: state.entries.flatMap((e) => {
          if (e.id !== id) {
            return [e];
          }
          return isFleeting(e) ? [] : [{ ...e, live: false, read: true }];
        }),
        pops: state.pops.filter((n) => n !== id),
      });
    },
    markAllRead: () => {
      if (state.entries.every((e) => e.read)) {
        return;
      }
      commit({ ...state, entries: state.entries.map((e) => (e.read ? e : { ...e, read: true })) });
    },
    markRead: (id) => {
      if (!state.entries.some((e) => e.id === id && !e.read)) {
        return;
      }
      commit({
        ...state,
        entries: state.entries.map((e) => (e.id === id ? { ...e, read: true } : e)),
      });
    },
    notify: (notice) => {
      const at = now();
      const twin =
        notice.kind === "loading"
          ? undefined
          : state.entries.find(
              (e) =>
                sameKey(e.notice, notice) && e.notice.kind !== "loading" && at - e.last < REPEAT_MS,
            );
      const placement = placementOf(notice);
      const entry: NoticeEntry =
        twin === undefined
          ? {
              again: 0,
              at,
              count: 1,
              id: nextId++,
              last: at,
              live: placement !== "centre",
              notice,
              placement,
              read: placement !== "centre" && placement !== "pop",
            }
          : {
              ...twin,
              again: twin.again + 1,
              count: twin.count + 1,
              last: at,
              live: placement !== "centre",
              notice,
              placement,
              read: placement !== "centre" && placement !== "pop",
            };
      const placed = place(state.entries, state.pops, entry);
      commit({
        ...state,
        ...placed,
        announcement: announce(entry),
        arrivals: placement === "centre" ? state.arrivals + 1 : state.arrivals,
      });
      return entry.id;
    },
    remove: (id) => {
      if (!state.entries.some((e) => e.id === id)) {
        return;
      }
      commit({
        ...state,
        entries: state.entries.filter((e) => e.id !== id),
        pops: state.pops.filter((n) => n !== id),
      });
    },
    removeByKey: (key) => {
      const gone = state.entries.filter((e) => e.notice.key === key).map((e) => e.id);
      if (gone.length === 0) {
        return;
      }
      commit({
        ...state,
        entries: state.entries.filter((e) => !gone.includes(e.id)),
        pops: state.pops.filter((n) => !gone.includes(n)),
      });
    },
    setCentreOpen: (open) => {
      if (state.centreOpen !== open) {
        commit({ ...state, centreOpen: open });
      }
    },
    skip: () => {
      const [head, ...rest] = state.pops;
      if (head !== undefined && rest.length > 0) {
        commit({ ...state, pops: [...rest, head] });
      }
    },
    snapshot: () => state,
    subscribe: (listener) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    update: (id, patch) => {
      const was = state.entries.find((e) => e.id === id);
      if (was === undefined) {
        return;
      }
      const notice = { ...was.notice, ...patch };
      const placement = placementOf(notice);
      const moved = placement !== was.placement;
      const entry: NoticeEntry = moved
        ? {
            ...was,
            last: now(),
            live: placement !== "centre",
            notice,
            placement,
            read: placement !== "centre" && placement !== "pop",
          }
        : { ...was, notice };
      const placed = place(state.entries, state.pops, entry);
      commit({
        ...state,
        ...placed,
        // Work is said at its start and at its outcome, never at each step of its progress.
        announcement: moved ? announce(entry) : state.announcement,
        arrivals: moved && placement === "centre" ? state.arrivals + 1 : state.arrivals,
      });
    },
  };
}

/** The pop-up to show and how many wait behind it; none while the centre is open. */
export function popOf(
  state: NotifyState,
): { readonly entry: NoticeEntry; readonly more: number } | null {
  if (state.centreOpen) {
    return null;
  }
  const [head, ...rest] = state.pops;
  const entry = state.entries.find((e) => e.id === head);
  return entry === undefined ? null : { entry, more: rest.length };
}

/** What is on screen in the work slot: the Undo bar, the receipt, the progress lines, newest first. */
export function workOf(state: NotifyState): {
  readonly undo: NoticeEntry | null;
  readonly receipt: NoticeEntry | null;
  readonly progress: readonly NoticeEntry[];
} {
  const live = state.entries.filter((e) => e.live);
  return {
    progress: live.filter((e) => e.placement === "progress"),
    receipt: live.find((e) => e.placement === "receipt") ?? null,
    undo: live.find((e) => e.placement === "undo") ?? null,
  };
}
