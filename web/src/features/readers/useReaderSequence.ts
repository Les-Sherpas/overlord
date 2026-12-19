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
 * Derives a `ReaderSequence`. Keeps the last seen object of the open entry and its index, so a gone entry stays on
 * screen and ↑ ↓ and advance continue from where it stood.
 */
export function useReaderSequence<E extends ReaderEntry>(
  entries: readonly E[],
  heldIds: ReadonlySet<string>,
  place: ReaderPlace,
): ReaderSequence<E> {
  const lastSeen = useRef<E | null>(null);
  const lastAt = useRef(0);
  const visible = entries.filter((entry) => !heldIds.has(entry.id));
  const shown = filterEntries(visible, place.filter);
  const openId = place.view === "reader" ? place.item : null;
  const live = openId === null ? undefined : visible.find((entry) => entry.id === openId);
  if (live !== undefined) {
    lastSeen.current = live;
  }
  const kept = lastSeen.current?.id === openId ? lastSeen.current : null;
  const open = live ?? kept;
  const held = openId !== null && heldIds.has(openId);
  const walk = shown.some((entry) => entry.id === openId) ? shown : visible;
  const at = walk.findIndex((entry) => entry.id === openId);
  if (at >= 0) {
    lastAt.current = at;
  }
  const from = at >= 0 ? at : lastAt.current - 0.5;
  return {
    at,
    cursorId: shown.some((entry) => entry.id === place.item) ? place.item : (shown[0]?.id ?? null),
    gone: openId !== null && live === undefined && !held && open !== null,
    held,
    inReader: openId !== null,
    nextUnanswered: () => {
      const start = Math.ceil(from + 0.01);
      const order = [...visible.slice(start), ...visible.slice(0, start)];
      return order.find((entry) => entry.id !== openId && entry.unanswered !== false);
    },
    open: openId === null ? null : open,
    shown,
    step: (direction) =>
      direction === 1
        ? walk.find((_, index) => index > from)
        : walk.findLast((_, index) => index < from),
    visible,
    walk,
  };
}
