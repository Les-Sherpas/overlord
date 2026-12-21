import { ChevronDownIcon, ChevronLeftIcon, ChevronUpIcon } from "lucide-react";
import type { ReactNode, RefObject } from "react";
import { Button } from "@/components/atoms/Button";
import { Count } from "@/components/atoms/Count";
import { DockRow } from "@/components/atoms/DockRow";
import { Kbd } from "@/components/atoms/Kbd";
import type { ReaderView } from "./readerTypes";

/** Where the open entry sits in what ↑ ↓ walk: "3 of 6", "3 of 12 · filtered". */
export type ReaderPosition = {
  /** 1-based. */
  readonly at: number;
  readonly of: number;
  readonly filtered: boolean;
};

/**
 * The reader's head row: back control and its hint, then "N of M" with ↑ ↓ (32px buttons, 44px on touch). Both numbers
 * roll as ↑ ↓ move or the list changes (`Count`).
 */
export function ReaderHead({
  title,
  noun,
  position,
  hasPrevious,
  hasNext,
  onBack,
  onStep,
}: {
  readonly title: string;
  readonly noun: string;
  /** Null while the entry is not in the sequence. */
  readonly position: ReaderPosition | null;
  readonly hasPrevious: boolean;
  readonly hasNext: boolean;
  readonly onBack: () => void;
  readonly onStep: (direction: 1 | -1) => void;
}) {
  return (
    <DockRow
      actions={
        <>
          {position === null ? null : (
            <span className="mr-1 whitespace-nowrap tabular-nums" data-reader-position="">
              <Count value={position.at} /> of <Count value={position.of} />
              {position.filtered ? " · filtered" : ""}
            </span>
          )}
          <Button
            aria-label={`Previous ${noun.toLowerCase()}`}
            disabled={!hasPrevious}
            onClick={() => onStep(-1)}
            size="control"
            iconOnly
            variant="ghost"
          >
            <ChevronUpIcon aria-hidden="true" />
          </Button>
          <Button
            aria-label={`Next ${noun.toLowerCase()}`}
            disabled={!hasNext}
            onClick={() => onStep(1)}
            size="control"
            iconOnly
            variant="ghost"
          >
            <ChevronDownIcon aria-hidden="true" />
          </Button>
        </>
      }
      facts={
        <>
          <Button aria-label={`Back to ${title}`} onClick={onBack} size="dense" variant="ghost">
            <ChevronLeftIcon aria-hidden="true" />
            {title}
          </Button>
          <span className="flex items-center gap-1 whitespace-nowrap max-md:hidden">
            <Kbd variant="hint">Esc</Kbd> or <Kbd variant="hint">←</Kbd> back
          </span>
        </>
      }
    />
  );
}

/**
 * The reader region, named by its heading (focused by the frame as it opens): the gone banner, the meta line, the title
 * and the body scrolling over the pinned action bar. Prose holds 68ch; the box takes no page centring.
 */
export function ReaderRegion({
  view,
  headingId,
  headingRef,
  regionRef,
  gone,
}: {
  readonly view: ReaderView;
  readonly headingId: string;
  readonly headingRef: RefObject<HTMLHeadingElement | null>;
  readonly regionRef: RefObject<HTMLElement | null>;
  /** The banner shown above the form when the entry left the list while open. */
  readonly gone: ReactNode;
}) {
  return (
    <section
      aria-labelledby={headingId}
      className="flex min-h-0 flex-1 flex-col bg-popover"
      ref={regionRef}
    >
      <div className="flex min-h-0 flex-1 flex-col gap-4 overflow-y-auto px-4 py-5 md:px-7 md:pb-6">
        {gone === null ? null : (
          <div
            className="flex max-w-[68ch] items-start gap-2 rounded-md border border-info-border bg-info-soft p-3 text-sm text-info"
            role="status"
          >
            <div className="min-w-0">{gone}</div>
          </div>
        )}
        {view.meta === undefined ? null : (
          <div className="flex flex-wrap items-center gap-x-2 gap-y-1 text-xs text-muted-foreground">
            {view.meta}
          </div>
        )}
        <h2
          className="max-w-[68ch] font-sans text-lg font-semibold text-balance outline-none"
          id={headingId}
          ref={headingRef}
          tabIndex={-1}
        >
          {view.heading}
        </h2>
        {view.body}
      </div>
      <div
        className="flex shrink-0 flex-wrap items-center gap-2 border-t border-border bg-popover px-4 py-2.5 md:pl-7"
        data-slot="reader-actions"
      >
        {view.actions}
        {view.hint === undefined ? null : (
          <span className="min-w-0 truncate text-xs text-muted-foreground max-[1100px]:hidden">
            {view.hint}
          </span>
        )}
      </div>
    </section>
  );
}
