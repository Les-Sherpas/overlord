import { MOTION_DURATION_S, MOTION_EASE, MOTION_FAST_S } from "@overlord/core/tokens/motion";
import { cn } from "cn";
import { ChevronRightIcon } from "lucide-react";
import { AnimatePresence, m } from "motion/react";
import { type ReactNode, type RefObject, useId, useLayoutEffect, useRef } from "react";
import {
  AnimatedItem,
  AnimatedList,
  type ListMotion,
  tintRow,
} from "@/components/atoms/AnimatedList";
import { Button } from "@/components/atoms/Button";
import { DockRow } from "@/components/atoms/DockRow";
import { Input } from "@/components/atoms/Input";
import { Kbd } from "@/components/atoms/Kbd";
import { ROW_FOCUS } from "@/lib/rowFocus";
import { FILTER_ABOVE, type ReaderEntry, type ReaderGroup } from "./readerTypes";

/** The open button of the row of entry `id` in `list`. */
export function rowButton(list: HTMLElement | null, id: string | null): HTMLElement | null {
  if (list === null || id === null) {
    return null;
  }
  for (const button of list.querySelectorAll<HTMLElement>("[data-reader-row]")) {
    if (button.dataset.readerRow === id) {
      return button;
    }
  }
  return null;
}

/** The keys that move and open, in the list head, hidden on touch and below the tablet width. */
function ListKeys() {
  return (
    <span className="flex items-center gap-1 whitespace-nowrap max-md:hidden">
      <Kbd variant="hint">↑</Kbd>
      <Kbd variant="hint">↓</Kbd> move · <Kbd variant="hint">↵</Kbd> open
    </span>
  );
}

/** What the list shows in place of rows when nothing waits. */
function EmptyList({ title, onLeave }: { readonly title: string; readonly onLeave: () => void }) {
  return (
    <div className="flex flex-col items-start gap-2 px-6 py-8" role="status">
      <p className="font-sans text-lg font-semibold">Nothing waits on you.</p>
      <p className="max-w-[68ch] text-sm text-muted-foreground">
        New {title.toLowerCase()} show here. The tab stays open until you leave it.
      </p>
      <Button onClick={onLeave} size="dense" variant="outline">
        Back to the Dashboard
      </Button>
    </div>
  );
}

export type ReaderListProps<E extends ReaderEntry> = {
  readonly title: string;
  readonly headline: ReactNode;
  readonly groups: readonly ReaderGroup[];
  /** Every live entry, filter not applied: the head counts "N of M" against it. */
  readonly total: number;
  /** The entries the filter lets through, in display order. */
  readonly shown: readonly E[];
  readonly filter: string;
  readonly onFilter: (text: string) => void;
  readonly cursorId: string | null;
  readonly onOpen: (id: string) => void;
  readonly onLeave: () => void;
  readonly renderRow: (entry: E) => ReactNode;
  /** The list's scrolling box, read by the frame to save its offset. */
  readonly scrollRef: RefObject<HTMLDivElement | null>;
  readonly filterRef: RefObject<HTMLInputElement | null>;
  /** The scrollTop to come back to. */
  readonly scroll: number;
  /** Set by the frame when the list returns from a reader: focus goes to the cursor row once, then it is cleared. */
  readonly restoreFocus: RefObject<boolean>;
  /** Marks for the rows that close up while a filter is on (the others fade out one by one). */
  readonly motion: ListMotion;
};

/** One row: an open button spanning it, the caller's content over it, the chevron. Controls in the content stay clickable. */
function Row<E extends ReaderEntry>({
  entry,
  cursor,
  labelId,
  onOpen,
  content,
}: {
  readonly entry: E;
  readonly cursor: boolean;
  readonly labelId: string;
  readonly onOpen: (id: string) => void;
  readonly content: ReactNode;
}) {
  return (
    <AnimatedItem
      as="li"
      className="relative border-b border-border-faint hover:bg-muted/70 data-[cursor=true]:bg-card has-[[data-reader-row]:focus-visible]:outline-2 has-[[data-reader-row]:focus-visible]:-outline-offset-2 has-[[data-reader-row]:focus-visible]:outline-ring has-[[data-reader-row]:focus-visible]:outline-solid"
      data-cursor={cursor}
      itemKey={entry.id}
    >
      <Button
        aria-labelledby={labelId}
        className={cn(
          ROW_FOCUS,
          "absolute inset-0 w-full cursor-pointer rounded-none focus-visible:outline-0",
        )}
        data-reader-row={entry.id}
        onClick={() => onOpen(entry.id)}
        tabIndex={cursor ? 0 : -1}
        variant="bare"
      />
      <div className="pointer-events-none relative flex min-w-0 items-center gap-2 px-4 py-2.5 pointer-coarse:min-h-11 pointer-coarse:py-3 [&_:is(a,button,input,select,textarea,[role=button])]:pointer-events-auto">
        <div className="min-w-0 flex-1" id={labelId}>
          {content}
        </div>
        <ChevronRightIcon aria-hidden="true" className="size-3.5 shrink-0 text-muted-foreground" />
      </div>
    </AnimatedItem>
  );
}

/** The scrolling box: the grouped rows, or the line that says the filter matched none. */
function ListBody<E extends ReaderEntry>(props: ReaderListProps<E> & { readonly ids: string }) {
  const { filter, shown, cursorId, ids } = props;
  return (
    <div className="min-h-0 flex-1 overflow-y-auto bg-sidebar" ref={props.scrollRef}>
      {shown.length === 0 ? (
        <p className="px-4 py-4 text-sm text-muted-foreground" role="status">
          Nothing matches “{filter}”.
        </p>
      ) : (
        // Unfiltered, a row that resolves fades out and closes up and one that arrives opens in; a filter's change
        // redraws at once (the list is keyed afresh as the filter comes and goes, and filtered it moves only marked rows).
        <AnimatedList
          aria-label={props.title}
          as="ul"
          className="flex flex-col"
          key={filter === "" ? "all" : "filtered"}
          {...(filter === "" ? { arrivals: true } : { motion: props.motion })}
        >
          {props.groups.flatMap((group) => {
            const rows = shown.filter((entry) => entry.group === group.key);
            return rows.length === 0
              ? []
              : [
                  <li
                    className="sticky top-0 z-10 flex items-baseline gap-2 bg-sidebar px-4 pt-2.5 pb-1 text-2xs font-semibold tracking-wider text-muted-foreground uppercase"
                    key={`group:${group.key}`}
                    role="presentation"
                  >
                    {group.heading}
                    <span className="text-subtle-foreground tabular-nums">{rows.length}</span>
                  </li>,
                  ...rows.map((entry) => (
                    <Row
                      content={props.renderRow(entry)}
                      cursor={entry.id === cursorId}
                      entry={entry}
                      key={entry.id}
                      labelId={`${ids}-${entry.id}`}
                      onOpen={props.onOpen}
                    />
                  )),
                ];
          })}
        </AnimatedList>
      )}
    </div>
  );
}

/** The list surface: head row (facts, filter, key hints), then the grouped rows or the empty state. */
export function ReaderList<E extends ReaderEntry>(props: ReaderListProps<E>) {
  const { filter, scrollRef, restoreFocus, scroll, cursorId, shown, total } = props;
  const ids = useId();
  const initial = useRef({ cursorId, scroll });
  useLayoutEffect(() => {
    const box = scrollRef.current;
    if (box !== null) {
      box.scrollTop = initial.current.scroll;
    }
    if (restoreFocus.current) {
      restoreFocus.current = false;
      const row = rowButton(box, initial.current.cursorId);
      row?.focus();
      // The row the reader came back from is tinted a moment, so the eye finds its place.
      const item = row?.closest("li");
      if (item != null) {
        tintRow(item);
      }
    }
  }, [scrollRef, restoreFocus]);
  const empty = total === 0;
  const showFilter = total > FILTER_ABOVE || filter !== "";
  return (
    <>
      <DockRow
        actions={empty || showFilter ? undefined : <ListKeys />}
        facts={
          <>
            <span className="whitespace-nowrap tabular-nums">
              {props.headline}
              {filter === "" ? "" : ` · ${shown.length} of ${total} · filtered`}
            </span>
            {showFilter ? (
              <Input
                aria-label={`Filter ${props.title.toLowerCase()}`}
                className="max-w-64 flex-1 font-mono text-xs"
                onChange={(event) => props.onFilter(event.target.value)}
                placeholder="Filter"
                ref={props.filterRef}
                type="search"
                value={filter}
              />
            ) : null}
          </>
        }
      />
      {/* The last row resolving fades the list out, then the empty state in: never a cut. */}
      <AnimatePresence initial={false} mode="wait">
        <m.div
          animate={{ opacity: 1, transition: { duration: MOTION_DURATION_S, ease: MOTION_EASE } }}
          className="flex min-h-0 flex-1 flex-col"
          exit={{ opacity: 0, transition: { duration: MOTION_FAST_S, ease: MOTION_EASE } }}
          initial={{ opacity: 0 }}
          key={empty ? "empty" : "rows"}
        >
          {empty ? (
            <EmptyList onLeave={props.onLeave} title={props.title} />
          ) : (
            <ListBody {...props} ids={ids} />
          )}
        </m.div>
      </AnimatePresence>
    </>
  );
}
