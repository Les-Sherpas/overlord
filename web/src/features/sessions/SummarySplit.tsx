/**
 * The split in a ticket's panel: the summary on the card above, the history on the sidebar surface below a full rule,
 * and on that rule a handle that copies the dock's own (`Dock.tsx`, `ResizeHandle`). The rules (floors, steps, keys)
 * are `@overlord/core/sessions/summarySplit`; this is the measuring, the storage and the drawing.
 */

import {
  clampSummary,
  percentOfPanel,
  SUMMARY_MIN_PX,
  SUMMARY_SPLIT_KEY,
  summaryKeyTarget,
  summaryMaxPx,
} from "@overlord/core/sessions/summarySplit";
import { cn } from "cn";
import {
  type KeyboardEvent,
  type PointerEvent,
  type ReactNode,
  type RefObject,
  useCallback,
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { useStoredSizes } from "@/lib/storage";
import { sessionsText } from "./sessions.i18n";

/** The split's state: the elements it measures, the height chosen (null: fit, capped at 45%) and what is drawn. */
export type SummarySplit = {
  /** The panel the summary and the history share: its height bounds the summary's. */
  readonly panel: RefObject<HTMLDivElement | null>;
  readonly pane: RefObject<HTMLDivElement | null>;
  readonly body: RefObject<HTMLDivElement | null>;
  /** The History header: on a phone a band stuck to the top, which the day headers stick under. */
  readonly band: RefObject<HTMLDivElement | null>;
  readonly paneId: string;
  /** The height the reader chose, remembered in this browser; null until they move the handle. */
  readonly chosen: number | null;
  /** The panel's height, 0 until measured. */
  readonly total: number;
  /** The summary's height as drawn now. */
  readonly current: number;
  /** The History header's height, what a day header sticks under on a phone. */
  readonly bandHeight: number;
  /** Whether the summary's content runs past its bottom edge: it then fades out there. */
  readonly clipped: boolean;
  readonly choose: (px: number, persist?: boolean) => void;
  readonly measure: () => void;
};

/** The split's state for one panel, measured after every draw and whenever the panel resizes. */
export function useSummarySplit(): SummarySplit {
  const [stored, setStored] = useStoredSizes(SUMMARY_SPLIT_KEY);
  const chosen = stored.summary ?? null;
  const panel = useRef<HTMLDivElement | null>(null);
  const pane = useRef<HTMLDivElement | null>(null);
  const body = useRef<HTMLDivElement | null>(null);
  const band = useRef<HTMLDivElement | null>(null);
  const paneId = useId();
  const [total, setTotal] = useState(0);
  const [drawn, setDrawn] = useState(0);
  const [bandHeight, setBandHeight] = useState(0);
  const [clipped, setClipped] = useState(false);
  const measure = useCallback(() => {
    setTotal(panel.current?.clientHeight ?? 0);
    setDrawn(pane.current?.offsetHeight ?? 0);
    setBandHeight(band.current?.offsetHeight ?? 0);
    const el = body.current;
    setClipped(el !== null && el.scrollHeight - el.scrollTop - el.clientHeight > 1);
  }, []);
  // The summary's content changes with every snapshot: read it again after each draw (a state set to the value it
  // already holds draws nothing more).
  useLayoutEffect(measure);
  useEffect(() => {
    const el = panel.current;
    // jsdom has no ResizeObserver: there the measure after each draw stands.
    if (el === null || typeof ResizeObserver === "undefined") {
      return;
    }
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    return () => observer.disconnect();
  }, [measure]);
  const current = chosen === null ? drawn : total > 0 ? clampSummary(chosen, total) : chosen;
  const choose = (px: number, persist = true) => setStored({ summary: px }, persist);
  return {
    band,
    bandHeight,
    body,
    choose,
    chosen,
    clipped,
    current,
    measure,
    pane,
    paneId,
    panel,
    total,
  };
}

/**
 * The summary: its height the reader's (held so the history keeps its floor), else its content's up to 45% of the
 * panel; it scrolls on its own and fades into the card at the bottom while more is below. On a phone it is part of the
 * panel's one scroller, at its full height.
 */
export function SummaryPane({
  split,
  phone,
  children,
}: {
  readonly split: SummarySplit;
  readonly phone: boolean;
  readonly children: ReactNode;
}) {
  const sized = !phone && split.chosen !== null;
  return (
    <div
      className={cn(
        "relative flex min-h-0 min-w-0 shrink-0 flex-col bg-card",
        sized ? null : "max-h-[45%] max-md:max-h-none",
      )}
      data-slot="summary-pane"
      id={split.paneId}
      ref={split.pane}
      style={sized ? { height: split.current } : undefined}
    >
      <div
        className="flex min-h-0 min-w-0 flex-auto flex-col gap-3 overflow-y-auto p-4 pb-3 max-md:overflow-visible"
        data-slot="summary-scroller"
        onScroll={split.measure}
        ref={split.body}
      >
        {children}
      </div>
      {split.clipped && !phone ? (
        <div
          aria-hidden="true"
          className="pointer-events-none absolute inset-x-0 bottom-0 h-8 bg-linear-to-b from-transparent to-card"
          data-testid="summary-fade"
        />
      ) : null}
    </div>
  );
}

/**
 * The rule between the summary and the history, and on it a `separator` (the W3C window-splitter pattern, the summary
 * its primary pane): dragged, or ↑/↓/Home/End while focused, it sets the summary's height, kept once the pointer lets
 * go.
 */
export function SplitHandle({ split }: { readonly split: SummarySplit }) {
  const dragged = useRef(false);
  const onPointerMove = (event: PointerEvent<HTMLDivElement>) => {
    const top = split.pane.current?.getBoundingClientRect().top;
    if (top !== undefined && event.currentTarget.hasPointerCapture(event.pointerId)) {
      dragged.current = true;
      split.choose(clampSummary(event.clientY - top, split.total), false);
    }
  };
  const onPointerUp = () => {
    if (dragged.current && split.chosen !== null) {
      split.choose(split.chosen);
    }
    dragged.current = false;
  };
  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const to = summaryKeyTarget(event.key, split.current, split.total);
    if (to !== null) {
      event.preventDefault();
      split.choose(to);
    }
  };
  return (
    <div className="relative h-px shrink-0 bg-border">
      {/* biome-ignore lint/a11y/useSemanticElements: a draggable split has no element of its own; `separator` is its ARIA role. */}
      <div
        aria-controls={split.paneId}
        aria-label={sessionsText("resizeSummary")}
        aria-orientation="horizontal"
        aria-valuemax={percentOfPanel(summaryMaxPx(split.total), split.total)}
        aria-valuemin={percentOfPanel(SUMMARY_MIN_PX, split.total)}
        aria-valuenow={percentOfPanel(split.current, split.total)}
        aria-valuetext={sessionsText("pixels", { n: split.current })}
        className="group absolute inset-x-0 -top-1 z-float flex h-2 cursor-row-resize touch-none items-center justify-center outline-none focus-visible:bg-ring"
        data-testid="summary-handle"
        onKeyDown={onKeyDown}
        onLostPointerCapture={onPointerUp}
        onPointerDown={(event) => event.currentTarget.setPointerCapture(event.pointerId)}
        onPointerMove={onPointerMove}
        role="separator"
        tabIndex={0}
      >
        <span className="h-0.5 w-8 rounded-full bg-border-strong group-hover:bg-ring" />
      </div>
    </div>
  );
}
