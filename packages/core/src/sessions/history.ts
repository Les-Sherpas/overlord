/**
 * A ticket's history as the panel reads it: its entries newest first, folded by kind and grouped by day, plus the
 * headless hook over the history read. A routine run (a dispatch, a wait released, a merge ticket granted) folds into
 * one row until it is opened; a block says how long it lasted.
 */

import type { HistoryEntry } from "@overlord/api/history/api";
import { historyEntries, ticketHistoryQuery } from "@overlord/api/history/api";
import { useInfiniteQuery } from "@tanstack/react-query";
import { useCallback, useEffect, useMemo, useRef } from "react";
import { instant, LOCALE, spanShort } from "../time";

/** A summary revision's data: what added, what dropped, and the progress before and after. */
export type SummaryPatch = {
  readonly add: readonly string[];
  readonly del: readonly string[];
  readonly progress: readonly [number, number];
};

/** A pull request an entry names. */
export type PrRef = { readonly repo: string; readonly pr: number };

function record(data: unknown): Record<string, unknown> | null {
  return typeof data === "object" && data !== null ? (data as Record<string, unknown>) : null;
}

/** A summary entry's patch, null for a summary whose data this build does not read. */
export function summaryPatch(e: HistoryEntry): SummaryPatch | null {
  const data = record(e.data);
  const patch = record(data?.patch);
  const progress = data?.progress;
  if (
    patch === null ||
    !Array.isArray(patch.add) ||
    !Array.isArray(patch.del) ||
    !Array.isArray(progress) ||
    progress.length !== 2
  ) {
    return null;
  }
  return {
    add: patch.add.map(String),
    del: patch.del.map(String),
    progress: [Number(progress[0]), Number(progress[1])],
  };
}

/** The pull request an entry names, null for one that names none. */
export function prOf(e: HistoryEntry): PrRef | null {
  const data = record(e.data);
  if (data === null || typeof data.repo !== "string" || typeof data.pr !== "number") {
    return null;
  }
  return { pr: data.pr, repo: data.repo };
}

/** A block's words for what it waits on (`the user's answer`), empty for one whose data names none. */
export function waitsOn(e: HistoryEntry): string {
  const on = record(e.data)?.on;
  return typeof on === "string" ? on : "";
}

/** A marker's tone: neutral, warning, done. */
export type MarkerTone = "neutral" | "ok" | "warn";

/** The tone of an entry's marker: a block warns, a merge or a close is done; the rest is neutral. */
export function markerTone(e: HistoryEntry): MarkerTone {
  switch (e.kind) {
    case "blocked":
      return "warn";
    case "closed":
    case "pr_merged":
      return "ok";
    case "merge_ticket":
      return e.text.toLowerCase().includes("revoked") ? "warn" : "neutral";
    default:
      return "neutral";
  }
}

/** The word each kind reads as in an entry's meta line. */
const KIND_LABEL: Readonly<Record<string, string>> = {
  blocked: "Blocked",
  closed: "Closed",
  created: "Created",
  dispatched: "Started",
  merge_ticket: "Merge ticket",
  note: "Note",
  pr_merged: "Merged",
  pr_opened: "Pull request",
  reassigned: "Reassigned",
  summary: "Summary revised",
  unblocked: "Unblocked",
};

/** A kind's word ("Summary revised"), the kind itself for one this build does not know. */
export function kindLabel(kind: string): string {
  return KIND_LABEL[kind] ?? kind;
}

/** A summary revision's progress move (`94% → 99%`), empty for an entry that is not one. */
export function progressDelta(e: HistoryEntry): string {
  const patch = e.kind === "summary" ? summaryPatch(e) : null;
  if (patch === null) {
    return "";
  }
  const pct = (v: number) => `${Math.round(v * 100)}%`;
  return `${pct(patch.progress[0])} → ${pct(patch.progress[1])}`;
}

/** One row of a day: one entry, or a routine run of two or more folded into one row the reader opens in place. */
export type HistoryRow =
  | { readonly kind: "entry"; readonly entry: HistoryEntry; readonly key: string }
  | {
      readonly kind: "run";
      readonly entries: readonly [HistoryEntry, ...HistoryEntry[]];
      /** What the run holds, oldest first (`Started, Merge ticket`). */
      readonly kinds: string;
      readonly span: string;
      /** The ID of a current or former member anchoring this run. */
      readonly key: number;
    };

/** One calendar day of the history (`2026-12-08`) and its rows, newest first. */
export type HistoryDay = {
  readonly day: string;
  readonly key: string;
  readonly rows: readonly HistoryRow[];
};

function dayKey(date: Date): string {
  return date.toLocaleDateString("en-CA");
}

/** The calendar day an instant falls on in the reader's zone, `2026-12-08`. */
export function dayOf(at: string): string {
  const ms = instant(at);
  return ms === null ? "" : dayKey(new Date(ms));
}

/** A day's header: `Today, Tue 8 Dec`, `Yesterday, Sun 6 Dec`, `Fri 7 Dec 2027`. */
export function dayLabel(day: string, now: number): string {
  const ms = Date.parse(`${day}T12:00:00`);
  if (!Number.isFinite(ms)) {
    return day;
  }
  const date = new Date(ms);
  const today = new Date(now);
  const words = date.toLocaleDateString(LOCALE, {
    day: "numeric",
    month: "short",
    weekday: "short",
    ...(date.getFullYear() === today.getFullYear() ? {} : { year: "numeric" }),
  });
  if (day === dayKey(today)) {
    return `Today, ${words}`;
  }
  today.setHours(12, 0, 0, 0);
  today.setDate(today.getDate() - 1);
  return day === dayKey(today) ? `Yesterday, ${words}` : words;
}

/** A time of day as the reader's zone writes it, `16:30`. */
export function clockOf(at: string): string {
  const ms = instant(at);
  return ms === null
    ? ""
    : new Date(ms).toLocaleTimeString(LOCALE, {
        hour: "2-digit",
        hourCycle: "h23",
        minute: "2-digit",
      });
}

/**
 * How long a block lasted (`48s`, `12m`): from its entry to the release that answered it, or to `now` while none did.
 * Empty for an entry that is not a block (a release with no block is not drawn with a span).
 */
export function blockSpan(e: HistoryEntry, entries: readonly HistoryEntry[], now: number): string {
  if (e.kind !== "blocked") {
    return "";
  }
  const from = instant(e.at);
  if (from === null) {
    return "";
  }
  const mine = blockOn(e);
  const release = entries.findLast(
    (other) =>
      other.kind === "unblocked" &&
      (instant(other.at) ?? 0) >= from &&
      (mine === "" || other.text.includes(mine) || waitsOn(other) === mine),
  );
  return spanShort((release === undefined ? now : (instant(release.at) ?? now)) - from);
}

/** A block's words for what it waits on, from its own text (`Waiting on the user's answer.`), empty for none. */
function blockOn(e: HistoryEntry): string {
  const on = waitsOn(e);
  if (on !== "") {
    return on;
  }
  const match = /^Waiting on (.+)\.$/u.exec(e.text);
  return match?.[1] ?? "";
}

function runKeys(
  entries: readonly HistoryEntry[],
  previous: readonly HistoryDay[],
): (run: readonly HistoryEntry[], fallback: number) => number {
  let present: Set<number> | undefined;
  const anchors = new Set<number>();
  const detached = new Map<number, number>();
  for (const day of previous) {
    for (const row of day.rows) {
      if (row.kind !== "run") {
        continue;
      }
      present ??= new Set(entries.map(({ id }) => id));
      if (present.has(row.key)) {
        anchors.add(row.key);
      } else {
        for (const { id } of row.entries) {
          detached.set(id, row.key);
        }
      }
    }
  }
  const inherited = new Set<number>();
  return (run, fallback) => {
    const anchor = run.find(({ id }) => anchors.has(id));
    if (anchor !== undefined) {
      return anchor.id;
    }
    for (const { id } of run) {
      const key = detached.get(id);
      // A detached key can be claimed once. It cannot collide with a fallback, which is always in the new entries.
      if (key !== undefined && !inherited.has(key)) {
        inherited.add(key);
        return key;
      }
    }
    return fallback;
  };
}

/**
 * The loaded entries by day, newest first. A routine run keeps its key as pages extend it or a refresh clips
 * its oldest members. If a run splits, at most one part inherits the key.
 */
export function historyDays(
  entries: readonly HistoryEntry[],
  previous: readonly HistoryDay[] = [],
): readonly HistoryDay[] {
  const keyOf = runKeys(entries, previous);
  const days: { day: string; key: string; rows: HistoryRow[] }[] = [];
  let run: [HistoryEntry, ...HistoryEntry[]] | undefined;
  const flush = () => {
    const rows = days.at(-1)?.rows;
    if (rows !== undefined && run !== undefined) {
      const newest = run[0];
      if (run.length === 1) {
        rows.push({ entry: newest, key: `e:${newest.id}`, kind: "entry" });
      } else {
        const oldest = run.at(-1) ?? newest;
        rows.push({
          entries: run,
          key: keyOf(run, oldest.id),
          kind: "run",
          kinds: [...new Set(run.map((r) => kindLabel(r.kind)).reverse())].join(", "),
          span: `${clockOf(oldest.at)}–${clockOf(newest.at)}`,
        });
      }
    }
    run = undefined;
  };
  for (const e of entries) {
    const at = dayOf(e.at);
    if (at !== days.at(-1)?.day) {
      flush();
      days.push({ day: at, key: `d:${at}`, rows: [] });
    }
    if (e.tier === "routine") {
      if (run === undefined) {
        run = [e];
      } else {
        run.push(e);
      }
      continue;
    }
    flush();
    days.at(-1)?.rows.push({ entry: e, key: `e:${e.id}`, kind: "entry" });
  }
  flush();
  return days;
}

/** How many milestone entries the loaded pages hold. */
export function milestoneCount(entries: readonly HistoryEntry[]): number {
  return entries.filter((e) => e.tier === "milestone").length;
}

export type TicketHistory = {
  readonly entries: readonly HistoryEntry[];
  /** Whether the oldest loaded page is the ticket's first: the story's start. */
  readonly atStart: boolean;
  readonly loading: boolean;
  /** Set when a read failed (the first, an older page, or the re-read of a moved head): the list keeps what it holds. */
  readonly error: Error | null;
  /** Reads again what failed: the older page, else the pages already loaded. */
  readonly retry: () => void;
  /** Reads one older page, after any current refresh; a no-op at the start or on failure until `retry`. */
  readonly older: () => void;
  readonly loadingOlder: boolean;
};

/**
 * The open ticket's history, its newest page first. When the snapshot's `history_head` moves, the loaded pages are
 * read again in place (the data stays on screen meanwhile), so an appended entry shows without the list reloading.
 */
export function useTicketHistory(
  project: string,
  slug: string,
  head: number | undefined,
  enabled = true,
): TicketHistory {
  const query = useInfiniteQuery({ ...ticketHistoryQuery(project, slug), enabled });
  const readAt = useRef(head);
  const olderAfterRefresh = useRef<{ project: string; slug: string } | null>(null);
  const { fetchNextPage, fetchStatus, hasNextPage, isError, isFetchingNextPage, refetch } = query;
  const idle = enabled && fetchStatus === "idle";
  // Head and older reads share one query. A pending pagination gesture uses the cursor after the head refresh.
  useEffect(() => {
    if (!idle) {
      return;
    }
    if (readAt.current !== head) {
      readAt.current = head;
      void refetch({ cancelRefetch: false });
      return;
    }
    const pending = olderAfterRefresh.current;
    olderAfterRefresh.current = null;
    if (pending?.project === project && pending.slug === slug && hasNextPage && !isError) {
      void fetchNextPage({ cancelRefetch: false });
    }
  }, [fetchNextPage, hasNextPage, head, idle, isError, project, refetch, slug]);
  const older = useCallback(() => {
    if (!enabled || isFetchingNextPage) {
      return;
    }
    if (!idle || readAt.current !== head) {
      olderAfterRefresh.current = { project, slug };
    } else if (hasNextPage && !isError) {
      void fetchNextPage({ cancelRefetch: false });
    }
  }, [enabled, fetchNextPage, hasNextPage, head, idle, isError, isFetchingNextPage, project, slug]);
  const { entries, atStart } = useMemo(() => historyEntries(query.data), [query.data]);
  return {
    atStart,
    entries,
    error: query.error,
    loading: query.isPending,
    loadingOlder: query.isFetchingNextPage,
    older,
    retry: () => {
      if (idle) {
        void (query.isFetchNextPageError ? fetchNextPage : refetch)({ cancelRefetch: false });
      }
    },
  };
}

/**
 * The entries a live update prepended: those newer than `newestSeen`, the newest id the reader's previous draw held.
 * Ids grow with each append, so an older page read at the end of the list is never counted. None on a first draw
 * (`newestSeen` null), so opening a panel never counts as news.
 */
export function freshEntries(
  entries: readonly HistoryEntry[],
  newestSeen: number | null,
): readonly HistoryEntry[] {
  return newestSeen === null ? [] : entries.filter((e) => e.id > newestSeen);
}
