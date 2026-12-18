"use client";

import type { ReaderPlace } from "@overlord/core/dock/readers";
import { MOTION_DURATION_S, MOTION_EASE, MOTION_FAST_S } from "@overlord/core/tokens/motion";
import { m } from "motion/react";
import { type ReactNode, type RefObject, useEffect, useId, useLayoutEffect, useRef } from "react";
import { useListMotion } from "@/components/atoms/AnimatedList";
import { useDockReaders } from "@/features/dock/DockProvider";
import { useAnnouncer } from "@/lib/announce";
import { useReducedMotion } from "@/lib/motion";
import { useHeldIds } from "./heldAnswers";
import { ReaderHead, ReaderRegion } from "./ReaderBody";
import { ReaderList } from "./ReaderList";
import type { ReaderControls, ReaderEntry, ReaderPushProps } from "./readerTypes";
import { useReaderActions } from "./useReaderActions";
import { type ReaderSequence, useReaderSequence } from "./useReaderSequence";

export type {
  ReaderControls,
  ReaderEntry,
  ReaderGroup,
  ReaderPushProps,
  ReaderView,
} from "./readerTypes";

/**
 * The push frame of a dock reader tab (variant A): the list, or the reader of one entry at the dock's full width, never
 * both in the tree. It owns the tab's place (`useDockReaders`), the list head, the filter, sticky group heads, the
 * reader head with "N of M" and ↑ ↓, the reader region with its pinned action bar, the empty state, the gone banner and
 * the keyboard map (`readerKeys.ts`), which listens on the document while mounted so Esc works before focus has entered
 * the frame. Entries whose answer is held (`useHeldIds`) are left out: an open one moves on at once; one that left the
 * live list without a hold is `gone` and its last seen object stays, locked, under a `role="status"` banner. Renders
 * nothing while the tab is closed.
 */
export function ReaderPush<E extends ReaderEntry>(props: ReaderPushProps<E>): ReactNode {
  const place = useDockReaders().placeOf(props.tab);
  return place === null ? null : <Frame {...props} place={place} />;
}

/** One surface at a time, cross-faded: the reader arrives with an 8px x-shift over 150ms, the list back in 100ms. */
function Surface({
  view,
  children,
}: {
  readonly view: "list" | "reader";
  readonly children: ReactNode;
}) {
  const still = useReducedMotion();
  const shift = still ? 0 : 8;
  return (
    <m.div
      animate={{ opacity: 1, x: 0 }}
      className="flex min-h-0 flex-1 flex-col"
      data-surface={view}
      initial={{ opacity: 0, x: view === "reader" ? shift : -shift }}
      transition={{
        duration: view === "reader" ? MOTION_DURATION_S : MOTION_FAST_S,
        ease: MOTION_EASE,
      }}
    >
      {children}
    </m.div>
  );
}

/** Moves focus to the reader's heading as an entry opens or changes, and says "Question 3 of 6" once per position. */
function useReaderArrival(
  sequence: ReaderSequence<ReaderEntry>,
  noun: string,
  headingRef: { current: HTMLHeadingElement | null },
): string {
  const [said, say] = useAnnouncer();
  const openId = sequence.open?.id ?? null;
  const spoken =
    openId === null || sequence.walk.length === 0
      ? null
      : `${noun} ${Math.max(sequence.at, 0) + 1} of ${sequence.walk.length}`;
  useLayoutEffect(() => {
    if (openId !== null) {
      headingRef.current?.focus({ preventScroll: true });
    }
  }, [openId, headingRef]);
  useEffect(() => {
    if (spoken !== null) {
      say(spoken);
    }
  }, [spoken, say]);
  return said;
}

/** The DOM nodes and flags the frame's parts share. */
function useFrameRefs() {
  const filter = useRef<HTMLInputElement>(null);
  const heading = useRef<HTMLHeadingElement>(null);
  const region = useRef<HTMLElement>(null);
  // Set by `back`: the list takes focus to its cursor row once it mounts.
  const restoreFocus = useRef(false);
  // The key that last acted is held down: the item cross-fade is skipped.
  const repeating = useRef(false);
  const scroll = useRef<HTMLDivElement>(null);
  return { filter, heading, region, repeating, restoreFocus, scroll };
}

function Frame<E extends ReaderEntry>(props: ReaderPushProps<E> & { readonly place: ReaderPlace }) {
  const { tab, noun, place } = props;
  const readers = useDockReaders();
  const sequence = useReaderSequence(props.entries, useHeldIds(tab), place);
  const { open, shown } = sequence;
  const motion = useListMotion();
  const refs = useFrameRefs();
  const said = useReaderArrival(sequence, noun, refs.heading);

  const { go, openEntry, back, advance, move } = useReaderActions({
    filterRef: refs.filter,
    place,
    regionRef: refs.region,
    repeating: refs.repeating,
    restoreFocus: refs.restoreFocus,
    scrollRef: refs.scroll,
    sequence,
    tab,
  });

  if (open === null) {
    return (
      <Surface key="list" view="list">
        <ReaderList
          {...props}
          cursorId={sequence.cursorId}
          filter={place.filter}
          filterRef={refs.filter}
          motion={motion}
          onFilter={(filter) => go({ filter })}
          onLeave={() => readers.close(tab)}
          onOpen={openEntry}
          restoreFocus={refs.restoreFocus}
          scroll={place.scroll}
          scrollRef={refs.scroll}
          shown={shown}
          total={sequence.visible.length}
        />
      </Surface>
    );
  }
  return (
    <OpenReader
      {...props}
      advance={advance}
      back={back}
      entry={open}
      headingRef={refs.heading}
      move={move}
      repeating={refs.repeating}
      regionRef={refs.region}
      said={said}
      sequence={sequence}
    />
  );
}

/** The reader surface of `entry`: head row, then the region, then the polite "Question 3 of 6" announcement. */
function OpenReader<E extends ReaderEntry>({
  entry,
  sequence,
  title,
  noun,
  place,
  said,
  advance,
  back,
  move,
  headingRef,
  regionRef,
  repeating,
  goneText,
  renderReader,
}: ReaderPushProps<E> & {
  readonly entry: E;
  readonly sequence: ReaderSequence<E>;
  readonly place: ReaderPlace;
  readonly said: string;
  readonly advance: () => void;
  readonly back: () => void;
  readonly move: (direction: 1 | -1) => void;
  readonly headingRef: RefObject<HTMLHeadingElement | null>;
  readonly regionRef: RefObject<HTMLElement | null>;
  readonly repeating: RefObject<boolean>;
}) {
  const headingId = useId();
  const { gone, at, walk, shown } = sequence;
  const controls: ReaderControls = { advance, back, gone };
  const filtered = place.filter !== "" && walk === shown;
  return (
    <Surface key="reader" view="reader">
      <ReaderHead
        count={at < 0 ? "" : `${at + 1} of ${walk.length}${filtered ? " · filtered" : ""}`}
        hasNext={sequence.step(1) !== undefined}
        hasPrevious={sequence.step(-1) !== undefined}
        noun={noun}
        onBack={back}
        onStep={move}
        title={title}
      />
      <m.div
        animate={{ opacity: 1 }}
        className="flex min-h-0 flex-1 flex-col"
        initial={{ opacity: 0 }}
        key={entry.id}
        transition={{ duration: repeating.current ? 0 : MOTION_DURATION_S, ease: MOTION_EASE }}
      >
        <ReaderRegion
          gone={gone ? goneText(entry) : null}
          headingId={headingId}
          headingRef={headingRef}
          regionRef={regionRef}
          view={renderReader(entry, controls)}
        />
      </m.div>
      <div aria-live="polite" className="sr-only">
        {said}
      </div>
    </Surface>
  );
}
