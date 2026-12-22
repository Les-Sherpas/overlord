import type { ReaderPlace, ReaderTab } from "@overlord/core/dock/readers";
import { type KeyboardEventHandler, type RefObject, useCallback, useEffect } from "react";
import { useDockReaders } from "@/features/dock/DockProvider";
import { rowButton } from "./ReaderList";
import { useReaderKeys } from "./readerKeys";
import type { ReaderEntry } from "./readerTypes";
import type { ReaderSequence } from "./useReaderSequence";

/** What the frame's controls and keys do to the tab's place. */
export type ReaderActions = {
  readonly go: (patch: Partial<ReaderPlace>) => void;
  readonly onKeyDown: KeyboardEventHandler<HTMLElement>;
  /** The reader of entry `id`; the list's scroll offset is saved first. */
  readonly openEntry: (id: string) => void;
  /** Back to the list, focus returning to the cursor row. */
  readonly back: () => void;
  /** The next unanswered entry's reader, else the list. */
  readonly advance: () => void;
  /** ↑ ↓: the cursor in the list, the entry in the reader. */
  readonly move: (direction: 1 | -1) => void;
};

/**
 * The frame's actions on the tab's place, bound to the keyboard map (`useReaderKeys`). Also moves an open entry whose
 * answer is held on at once, and falls back to the list when the place names an entry that was never seen.
 */
export function useReaderActions<E extends ReaderEntry>({
  tab,
  place,
  sequence,
  frameRef,
  headingRef,
  scrollRef,
  regionRef,
  filterRef,
  restoreFocus,
  repeating,
}: {
  readonly tab: ReaderTab;
  readonly place: ReaderPlace;
  readonly sequence: ReaderSequence<E>;
  readonly frameRef: RefObject<HTMLElement | null>;
  readonly headingRef: RefObject<HTMLElement | null>;
  readonly scrollRef: RefObject<HTMLElement | null>;
  readonly regionRef: RefObject<HTMLElement | null>;
  readonly filterRef: RefObject<HTMLInputElement | null>;
  readonly restoreFocus: RefObject<boolean>;
  readonly repeating: RefObject<boolean>;
}): ReaderActions {
  const readers = useDockReaders();
  const go = useCallback(
    (patch: Partial<ReaderPlace>) => readers.setPlace(tab, patch),
    [readers, tab],
  );
  const openEntry = (id: string) =>
    go({ item: id, scroll: scrollRef.current?.scrollTop ?? 0, view: "reader" });
  const back = () => {
    restoreFocus.current = true;
    go({ item: sequence.open?.id ?? place.item, view: "list" });
  };
  const advance = () => {
    const next = sequence.nextUnanswered();
    go(next === undefined ? { item: null, view: "list" } : { item: next.id, view: "reader" });
  };
  const moveCursor = (direction: 1 | -1) => {
    const { shown } = sequence;
    const from = shown.findIndex((entry) => entry.id === sequence.cursorId);
    const next = shown[Math.min(Math.max(from + direction, 0), shown.length - 1)];
    if (next !== undefined) {
      go({ item: next.id });
      rowButton(scrollRef.current, next.id)?.focus();
    }
  };
  const move = (direction: 1 | -1) => {
    const next = sequence.inReader ? sequence.step(direction) : undefined;
    if (!sequence.inReader) {
      moveCursor(direction);
    } else if (next !== undefined) {
      go({ item: next.id });
    }
  };
  const onKeyDown = useReaderKeys(
    frameRef,
    sequence.inReader,
    {
      back,
      blur: () => {
        const fallback = headingRef.current ?? rowButton(scrollRef.current, sequence.cursorId);
        if (fallback !== null) {
          fallback.focus({ preventScroll: true });
        } else if (document.activeElement instanceof HTMLElement) {
          document.activeElement.blur();
        }
      },
      close: () => readers.close(tab),
      filter: () => filterRef.current?.focus(),
      next: () => move(1),
      open: () => sequence.cursorId !== null && openEntry(sequence.cursorId),
      previous: () => move(-1),
      send: () =>
        regionRef.current
          ?.querySelector<HTMLButtonElement>("[data-reader-primary]:not(:disabled)")
          ?.click(),
    },
    repeating,
  );
  // An open entry whose answer is held moves on; one with nothing to show falls back to the list.
  useEffect(() => {
    if (sequence.held) {
      advance();
    } else if (sequence.inReader && sequence.open === null) {
      go({ view: "list" });
    }
  });
  return { advance, back, go, move, onKeyDown, openEntry };
}
