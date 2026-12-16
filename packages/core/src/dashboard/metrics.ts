/**
 * The dashboard's default cards as numbers, from the snapshot the page already reads: pure, so each card is a function
 * of the snapshot and a clock.
 */
import type { SlotState, Snapshot } from "@overlord/api/client/types.gen";
import { attentionOf } from "../sessions/attention";
import { panelRows } from "../sessions/rows";
import { isOpen } from "../sessions/status";

/** Open tasks in one class each, the loudest first: the same classes and tones as the Tasks page's pulse. */
export type TaskMix = {
  readonly down: number;
  readonly stuck: number;
  readonly asking: number;
  readonly working: number;
  /** Open with no session at work on it: queued, idle, between turns. */
  readonly waiting: number;
  /** The down and stuck tasks, the ones to look at, at most three, by attention then queue order. */
  readonly trouble: readonly {
    readonly slug: string;
    readonly title: string;
    readonly down: boolean;
  }[];
};

export function taskMix(snapshot: Snapshot): TaskMix {
  const mix = { asking: 0, down: 0, stuck: 0, waiting: 0, working: 0 };
  const trouble: { slug: string; title: string; down: boolean }[] = [];
  for (const row of panelRows(snapshot)) {
    if (!isOpen(row.subject)) {
      continue;
    }
    const attention = row.activity === null ? undefined : attentionOf(row);
    if (attention === "destructive" || attention === "warn") {
      const down = attention === "destructive";
      mix[down ? "down" : "stuck"] += 1;
      trouble.push({ down, slug: row.subject.slug, title: row.subject.title });
    } else if (attention === "info") {
      mix.asking += 1;
    } else if (row.activity === "working") {
      mix.working += 1;
    } else {
      mix.waiting += 1;
    }
  }
  return { ...mix, trouble: trouble.slice(0, 3) };
}

export function openCount(mix: TaskMix): number {
  return mix.down + mix.stuck + mix.asking + mix.working + mix.waiting;
}

/** One day of the week behind `now`: its local midnight and how many tasks closed and opened that day. */
export type Day = { readonly start: number; readonly closed: number; readonly opened: number };

const DAY_MS = 24 * 60 * 60 * 1000;

/** The last seven local days, the oldest first and today last: tasks closed and opened each day. */
export function lastSevenDays(snapshot: Snapshot, now: number): Day[] {
  const today = new Date(now);
  today.setHours(0, 0, 0, 0);
  const first = today.getTime() - 6 * DAY_MS;
  const days = Array.from({ length: 7 }, (_, i) => ({
    closed: 0,
    opened: 0,
    start: first + i * DAY_MS,
  }));
  const dayOf = (iso: string | null): number => {
    if (iso === null) {
      return -1;
    }
    const at = Date.parse(iso);
    return Number.isNaN(at) || at < first || at > now ? -1 : Math.floor((at - first) / DAY_MS);
  };
  for (const s of snapshot.table.subjects ?? []) {
    const closed = days[dayOf(s.closed)];
    if (closed !== undefined) {
      closed.closed += 1;
    }
    const opened = days[dayOf(s.created)];
    if (opened !== undefined) {
      opened.opened += 1;
    }
  }
  return days;
}

/** The merge queue in the order a pull request moves through it. */
export type MergeMix = {
  readonly preparing: number;
  readonly ready: number;
  readonly merging: number;
  /** Merged pull requests still on the board. */
  readonly merged: number;
  /** Reviews waiting for a reviewer; null while the workspace runs no pool. */
  readonly reviews: number | null;
};

const MERGE_CLASS: Readonly<Record<SlotState, keyof MergeMix | null>> = {
  called: "merging",
  cancelled: null,
  expired: null,
  merged: "merged",
  ordered: "preparing",
  preparing: "preparing",
  ready: "ready",
};

export function mergeMix(snapshot: Snapshot): MergeMix {
  const mix = { merged: 0, merging: 0, preparing: 0, ready: 0 };
  for (const slot of snapshot.status?.merge_slots ?? []) {
    const cls = MERGE_CLASS[slot.state];
    if (cls !== null && cls !== "reviews") {
      mix[cls] += 1;
    }
  }
  return { ...mix, reviews: snapshot.status?.review_waiting ?? null };
}

export function inQueue(mix: MergeMix): number {
  return mix.preparing + mix.ready + mix.merging;
}
