import type { ReaderPlace } from "@overlord/core/dock/readers";
import { useRef } from "react";
import type { ReaderEntry } from "./readerTypes";

/** The entries whose `filterText` holds every word of `text` (case-insensitive), in their order. */
export function filterEntries<E extends ReaderEntry>(
  entries: readonly E[],
  text: string,
): readonly E[] {
  const words = text.toLowerCase().split(/\s+/u).filter(Boolean);
  if (words.length === 0) {
    return entries;
  }
  return entries.filter((entry) => {
    const hay = entry.filterText.toLowerCase();
    return words.every((word) => hay.includes(word));
  });
}

/** What the frame knows about where the tab is, derived from its place and the live entries. */
export type ReaderSequence<E extends ReaderEntry> = {
  /** Live entries minus those whose answer is held. */
  readonly visible: readonly E[];
  /** `visible` through the filter. */
  readonly shown: readonly E[];
  readonly inReader: boolean;
  /** The entry the reader shows: the live one, else the last seen one while it is gone; null in the list. */
  readonly open: E | null;
  /** The open entry left the live list and is not merely held: the reader keeps it, locked, under a banner. */
  readonly gone: boolean;
  /** The open entry's answer is held: the frame moves on at once. */
  readonly held: boolean;
  /** The list the ↑ ↓ and "N of M" walk: `shown` when the open entry is in it, else `visible`. */
  readonly walk: readonly E[];
  /** The open entry's index in `walk`, -1 when it is not there (gone). */
  readonly at: number;
  /** The row the cursor is on: the place's item when shown, else the first shown row. */
  readonly cursorId: string | null;
  /** The entry `direction` steps from the open one (from the last known spot while gone), if any. */
  readonly step: (direction: 1 | -1) => E | undefined;
  /** The next unanswered entry after the open one, wrapping, never the open one; undefined when none. */
  readonly nextUnanswered: () => E | undefined;
};

/**
 * Finds the disappeared item's gap using a surviving neighbor. An index from the old order is not a position in the
 * new order: earlier rows may have vanished in the same update.
 */
function gapOf<E extends ReaderEntry>(now: readonly E[], before: readonly E[], id: string): number {
  const index = before.findIndex((entry) => entry.id === id);
  if (index < 0) {
    return -0.5;
  }
  const current = new Map<string, number>();
  now.forEach((entry, at) => {
    current.set(entry.id, at);
  });
  for (let at = index + 1; at < before.length; at += 1) {
    const entry = before[at];
    const next = entry === undefined ? undefined : current.get(entry.id);
    if (next !== undefined) {
      return next - 0.5;
    }
  }
  for (let at = index - 1; at >= 0; at -= 1) {
    const entry = before[at];
    const prior = entry === undefined ? undefined : current.get(entry.id);
    if (prior !== undefined) {
      return prior + 0.5;
    }
  }
  return -0.5;
}

function unansweredAfter<E extends ReaderEntry>(
  entries: readonly E[],
  from: number,
  openId: string | null,
): E | undefined {
  let first: E | undefined;
  for (const [at, entry] of entries.entries()) {
    if (entry.id !== openId && entry.unanswered !== false) {
      if (at > from) {
        return entry;
      }
      first ??= entry;
    }
  }
  return first;
}

function useLastSeen<E extends ReaderEntry>(
  id: string | null,
  live: E | undefined,
  visible: readonly E[],
): { readonly entry: E; readonly visible: readonly E[] } | null {
  const last = useRef<{ readonly entry: E; readonly visible: readonly E[] } | null>(null);
  if (live !== undefined && (last.current?.entry !== live || last.current.visible !== visible)) {
    last.current = { entry: live, visible };
  }
  return last.current?.entry.id === id ? last.current : null;
}

/** Keeps the last seen entry and its sequence so a settled item stays readable and both traversals keep their place. */
export function useReaderSequence<E extends ReaderEntry>(
  entries: readonly E[],
  heldIds: ReadonlySet<string>,
  place: ReaderPlace,
): ReaderSequence<E> {
  const visible = heldIds.size === 0 ? entries : entries.filter((entry) => !heldIds.has(entry.id));
  const shown = filterEntries(visible, place.filter);
  const openId = place.view === "reader" ? place.item : null;
  const allAt = visible.findIndex((entry) => entry.id === openId);
  const live = allAt < 0 ? undefined : visible[allAt];
  const kept = useLastSeen(openId, live, visible);
  const open = live ?? kept?.entry ?? null;
  const held = openId !== null && heldIds.has(openId);
  const shownAt = shown === visible ? allAt : shown.findIndex((entry) => entry.id === openId);
  const goneMatches =
    live === undefined && kept !== null && filterEntries([kept.entry], place.filter).length > 0;
  const walk = shownAt >= 0 || goneMatches ? shown : visible;
  const at = walk === visible ? allAt : shownAt;
  const from = at < 0 && kept !== null ? gapOf(walk, kept.visible, kept.entry.id) : at;
  return {
    at,
    cursorId: shown.some((entry) => entry.id === place.item) ? place.item : (shown[0]?.id ?? null),
    gone: openId !== null && live === undefined && !held && open !== null,
    held,
    inReader: openId !== null,
    nextUnanswered: () => {
      const before = held ? entries : kept?.visible;
      const after =
        allAt < 0 && before !== undefined && openId !== null
          ? gapOf(visible, before, openId)
          : allAt;
      return unansweredAfter(visible, after, openId);
    },
    open,
    shown,
    step: (direction) => walk[direction === 1 ? Math.floor(from) + 1 : Math.ceil(from) - 1],
    visible,
    walk,
  };
}
