"use client";

import type { ReaderPlace } from "@overlord/core/dock/readers";
import {
  MOTION_DURATION_S,
  MOTION_EASE,
  MOTION_EASE_MOVE,
  MOTION_FAST_S,
  MOTION_NUDGE_PX,
  MOTION_PUSH_PX,
  MOTION_RECEDE_PX,
  MOTION_SLOW_S,
} from "@overlord/core/tokens/motion";
import { cn } from "cn";
import { AnimatePresence, m, useIsPresent } from "motion/react";
import {
  type ReactNode,
  type RefObject,
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { useListMotion } from "@/components/atoms/AnimatedList";
import { Button } from "@/components/atoms/Button";
import { useDockReaders } from "@/features/dock/DockProvider";
import { useAnnouncer } from "@/lib/announce";
import { useReducedMotion } from "@/lib/motion";
import { resolveLocalHeldAnswer, useHeldIds, useLocalHeldAnswer } from "./heldAnswers";
import { ReaderHead, ReaderRegion } from "./ReaderBody";
import { ReaderList, type ReaderListProps } from "./ReaderList";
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
 * The push frame of a dock reader tab (variant A): the list, or the reader of one entry at the dock's full width; both
 * are in the tree only while one pushes over the other (the one leaving is inert, out of the flow). It owns the tab's
 * place (`useDockReaders`), the list head, the filter, sticky group heads, the reader head with "N of M" and ↑ ↓, the
 * reader region with its pinned action bar, the empty state, the gone banner and the keyboard map (`readerKeys.ts`),
 * which listens on the document while mounted so Esc works before focus has entered the frame. Entries whose answer is
 * held (`useHeldIds`) are left out: an open one moves on at once; one that left the live list without a hold is `gone`
 * and its last seen object stays, locked, under a `role="status"` banner. Renders nothing while the tab is closed.
 */
export function ReaderPush<E extends ReaderEntry>(props: ReaderPushProps<E>): ReactNode {
  const place = useDockReaders().placeOf(props.tab);
  return place === null ? null : <Frame {...props} place={place} />;
}

/**
 * `ref` while the component it is given to is present, else a ref of its own: a surface or item that is leaving lets go
 * of the frame's shared nodes in the commit its successor takes them, so its unmount, later, never clears the successor's.
 */
function usePresentRef<T>(ref: RefObject<T | null>): RefObject<T | null> {
  const spare = useRef<T | null>(null);
  return useIsPresent() ? ref : spare;
}

/**
 * One surface of the push, on the shared X axis: the reader lives to the right, the list to the left. Opening, the list
 * recedes `MOTION_RECEDE_PX` and fades out (`--motion-fast`) while the reader travels `MOTION_PUSH_PX` in from the right
 * (`--motion-slow`), fading in only once the list has gone (a fade-through: the two never show their text over each
 * other); back plays it in reverse. The reader is drawn over the list either way. The surface leaving is taken out of the
 * flow (over its successor's place), inert and hidden from assistive tech. Reduced motion keeps the fade-through alone.
 */
function Surface({
  view,
  children,
}: {
  readonly view: "list" | "reader";
  readonly children: ReactNode;
}) {
  const present = useIsPresent();
  const still = useReducedMotion();
  const away = still ? 0 : view === "reader" ? MOTION_PUSH_PX : -MOTION_RECEDE_PX;
  return (
    <m.div
      animate={{
        opacity: 1,
        transition: {
          opacity: { delay: MOTION_FAST_S, duration: MOTION_DURATION_S, ease: MOTION_EASE },
          x: { duration: MOTION_SLOW_S, ease: MOTION_EASE },
        },
        x: 0,
      }}
      aria-hidden={present ? undefined : true}
      className={cn(
        // `isolate`: what a surface stacks inside it (the list's sticky heads) stays under the reader.
        "isolate flex min-h-0 flex-1 flex-col",
        present ? "relative" : "pointer-events-none absolute inset-0",
        view === "reader" && "z-10",
      )}
      data-surface={view}
      exit={{
        opacity: 0,
        transition: {
          opacity: { duration: MOTION_FAST_S, ease: MOTION_EASE_MOVE },
          x: { duration: MOTION_DURATION_S, ease: MOTION_EASE_MOVE },
        },
        x: away,
      }}
      inert={!present}
      initial={{ opacity: 0, x: away }}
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
  const spoken = sequence.at < 0 ? null : `${noun} ${sequence.at + 1} of ${sequence.walk.length}`;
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
  const frame = useRef<HTMLDivElement>(null);
  const heading = useRef<HTMLHeadingElement>(null);
  const region = useRef<HTMLElement>(null);
  // Set by `back`: the list takes focus to its cursor row once it mounts.
  const restoreFocus = useRef(false);
  // The key that last acted is held down: the item cross-fade is skipped.
  const repeating = useRef(false);
  const scroll = useRef<HTMLDivElement>(null);
  return { filter, frame, heading, region, repeating, restoreFocus, scroll };
}

/** The list surface's list, holding the frame's scroll box and filter field only while it is the surface shown. */
function PresentList<E extends ReaderEntry>(props: ReaderListProps<E>) {
  const scrollRef = usePresentRef(props.scrollRef);
  const filterRef = usePresentRef(props.filterRef);
  return <ReaderList {...props} filterRef={filterRef} scrollRef={scrollRef} />;
}

/** Secondary answer actions, hosted outside the dock's tab panels while the main Undo slot is occupied. */
export function HeldAnswerActions(): ReactNode {
  const answer = useLocalHeldAnswer();
  if (answer === null) {
    return null;
  }
  return (
    <div className="flex shrink-0 flex-wrap items-center gap-2 border-border border-t bg-card px-3 py-2">
      <p className="min-w-0 flex-1 wrap-anywhere text-muted-foreground text-xs" role="status">
        Answer pending · {answer.label}
      </p>
      <Button
        onClick={() => resolveLocalHeldAnswer(answer, "cancel")}
        size="dense"
        variant="outline"
      >
        Undo answer
      </Button>
      <Button onClick={() => resolveLocalHeldAnswer(answer, "accept")} size="dense" variant="ghost">
        Send now
      </Button>
    </div>
  );
}

function Frame<E extends ReaderEntry>(props: ReaderPushProps<E> & { readonly place: ReaderPlace }) {
  const { tab, noun, place } = props;
  const readers = useDockReaders();
  const sequence = useReaderSequence(props.entries, useHeldIds(tab), place);
  const { open, shown } = sequence;
  const motion = useListMotion();
  const refs = useFrameRefs();
  const said = useReaderArrival(sequence, noun, refs.heading);

  const { go, openEntry, back, advance, move, onKeyDown } = useReaderActions({
    filterRef: refs.filter,
    frameRef: refs.frame,
    headingRef: refs.heading,
    place,
    regionRef: refs.region,
    repeating: refs.repeating,
    restoreFocus: refs.restoreFocus,
    scrollRef: refs.scroll,
    sequence,
    tab,
  });

  return (
    // biome-ignore lint/a11y/noStaticElementInteractions: keyboard events from focused controls must reach the reader before the enclosing sheet handles Escape.
    <div
      className="relative flex min-h-0 flex-1 flex-col overflow-hidden"
      onKeyDown={onKeyDown}
      ref={refs.frame}
    >
      <AnimatePresence initial={false}>
        {open === null ? (
          <Surface key="list" view="list">
            <PresentList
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
        ) : (
          <Surface key="reader" view="reader">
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
          </Surface>
        )}
      </AnimatePresence>
    </div>
  );
}

/** Which way ↑ ↓ last travelled (1 down the list, -1 up) and whether a held key drove it (no animation then). */
type Travel = { readonly direction: 1 | -1; readonly instant: boolean };

/**
 * One entry's region, on the shared Y axis: the next one comes up from below while the one left goes up and out, the
 * previous one the other way (`MOTION_NUDGE_PX`), a fade-through: the one left fades out (`--motion-fast`), then the one
 * coming fades in (`--motion-duration`), so their text never overlaps; a held key swaps at once.
 * The one leaving is out of the flow, under the one coming, inert and hidden from assistive tech. Reduced motion keeps
 * the fade-through alone.
 */
function ReaderItem({
  travel,
  children,
}: {
  readonly travel: Travel;
  readonly children: ReactNode;
}) {
  const present = useIsPresent();
  const still = useReducedMotion();
  const nudge = still ? 0 : MOTION_NUDGE_PX;
  return (
    <m.div
      animate="shown"
      aria-hidden={present ? undefined : true}
      className={cn(
        "flex min-h-0 flex-1 flex-col",
        present ? "relative z-10" : "pointer-events-none absolute inset-0",
      )}
      custom={travel}
      exit="left"
      inert={!present}
      initial="coming"
      variants={{
        coming: ({ direction }: Travel) => ({ opacity: 0, y: direction * nudge }),
        left: ({ direction, instant }: Travel) => ({
          opacity: 0,
          transition: { duration: instant ? 0 : MOTION_FAST_S, ease: MOTION_EASE_MOVE },
          y: -direction * nudge,
        }),
        shown: ({ instant }: Travel) => ({
          opacity: 1,
          transition: instant
            ? { duration: 0 }
            : {
                opacity: { delay: MOTION_FAST_S, duration: MOTION_DURATION_S, ease: MOTION_EASE },
                y: { duration: MOTION_SLOW_S, ease: MOTION_EASE },
              },
          y: 0,
        }),
      }}
    >
      {children}
    </m.div>
  );
}

/**
 * The region of the open entry, holding the frame's heading and region nodes only while it is the entry shown; its
 * heading's id is its own, so the entry leaving and the one coming never share one.
 */
function PresentRegion({
  headingRef,
  regionRef,
  ...rest
}: Omit<Parameters<typeof ReaderRegion>[0], "headingId">) {
  return (
    <ReaderRegion
      {...rest}
      headingId={useId()}
      headingRef={usePresentRef(headingRef)}
      regionRef={usePresentRef(regionRef)}
    />
  );
}

/** Which way the open entry moved last: down when it sits at or after the one before (an answer moves on down). */
function useTravel(id: string, at: number, repeating: RefObject<boolean>): Travel {
  const [last, setLast] = useState({ at, direction: 1 as 1 | -1, id });
  let direction = last.direction;
  if (last.id !== id) {
    direction = at >= last.at ? 1 : -1;
    setLast({ at, direction, id });
  }
  return { direction, instant: repeating.current };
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
  const { gone, at, walk, shown } = sequence;
  const controls: ReaderControls = { advance, back, gone };
  const filtered = place.filter !== "" && walk === shown;
  const travel = useTravel(entry.id, at, repeating);
  return (
    <>
      <ReaderHead
        hasNext={sequence.step(1) !== undefined}
        hasPrevious={sequence.step(-1) !== undefined}
        noun={noun}
        onBack={back}
        onStep={move}
        position={at < 0 ? null : { at: at + 1, filtered, of: walk.length }}
        title={title}
      />
      <div className="relative flex min-h-0 flex-1 flex-col overflow-hidden">
        <AnimatePresence custom={travel} initial={false}>
          <ReaderItem key={entry.id} travel={travel}>
            <PresentRegion
              gone={gone ? goneText(entry) : null}
              headingRef={headingRef}
              regionRef={regionRef}
              view={renderReader(entry, controls)}
            />
          </ReaderItem>
        </AnimatePresence>
      </div>
      <div aria-live="polite" className="sr-only">
        {said}
      </div>
    </>
  );
}
