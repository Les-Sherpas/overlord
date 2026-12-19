import { ABOVE, type Box } from "@overlord/core/chat/navigator/layout";
import { distanceFromBottom, STICK_THRESHOLD } from "@overlord/core/chat/stickToBottom";
import {
  anchorAt,
  covers,
  type DrawnSpan,
  estimateOf,
  type HeldWindow,
  type RowAnchor,
  type RowRange,
  rangeOf,
  rowAt,
  rowTops,
  spansOf,
} from "@overlord/core/chat/transcriptWindow";
import { type RefObject, useCallback, useEffect, useLayoutEffect, useReducer, useRef } from "react";
import { flushSync } from "react-dom";
import { userScrolls } from "./useStickToBottom";

/** The attribute every drawn row of the window carries, its row key: the element measured for the row's height. */
export const WINDOW_ROW_ATTR = "data-window-row";

/** Rows drawn beyond each edge of the view, at least: a wheel turn or a Page Down lands on rows already drawn. */
const MIN_OVERSCAN_PX = 600;

/**
 * The browser keeps the view on the row it shows when rows above it change height (CSS scroll anchoring, Chromium and
 * Firefox), and does it inside a smooth scroll under way, which a script setting the offset would cut short. Where it
 * does, the window leaves height changes to it and moves the view itself only to a row asked for; elsewhere (WebKit,
 * jsdom) the window keeps the view on its row itself.
 */
const BROWSER_ANCHORS =
  typeof CSS !== "undefined" &&
  typeof CSS.supports === "function" &&
  CSS.supports("overflow-anchor", "auto");

/** Rows drawn beyond each edge of a view `view` px tall: one view, at least `MIN_OVERSCAN_PX`. */
function overscanOf(view: number): number {
  return Math.max(MIN_OVERSCAN_PX, view);
}

/** One row of the window (a turn of the log), in the log's order. */
export type WindowRow = {
  readonly key: string;
  /** The keys of the rows inside it the navigator measures and jumps to (`data-nav-key`), in order. */
  readonly navKeys: readonly string[];
  /** The entry keys of the messages inside it a citation names (`data-cite-key`). */
  readonly citeKeys: readonly string[];
};

/** What the rest of the page asks of a log's window: draw a row it keeps out, and where its undrawn rows sit. */
type WindowHandle = {
  /** Draws the row holding `key` (a nav key or a cite key) and brings it into the view; false when none holds it. */
  readonly reveal: (key: string) => boolean;
  /** The navigator's rows the window does not draw, at the place they would take in the log's content. */
  readonly undrawnBoxes: () => ReadonlyMap<string, Box>;
};

/** The logs on the page that draw a window of their rows, by their scroller. */
const windows = new Map<HTMLElement, WindowHandle>();

/**
 * The element carrying `attr="key"` (`data-nav-key`, `data-cite-key`) in `log`, or in any log on the page: drawn first,
 * and the view scrolled near it, if its log keeps it out of its window. Null when no log holds it.
 */
export function revealRow(attr: string, key: string, log?: HTMLElement | null): HTMLElement | null {
  const selector = `[${attr}="${CSS.escape(key)}"]`;
  const drawn = (log ?? document).querySelector<HTMLElement>(selector);
  if (drawn !== null) {
    return drawn;
  }
  for (const [scroller, handle] of windows) {
    if ((log == null || scroller === log) && handle.reveal(key)) {
      return scroller.querySelector<HTMLElement>(selector);
    }
  }
  return null;
}

/** The navigator's rows `log` keeps out of its window, at their place in its content; none for a log that draws all. */
export function undrawnBoxes(log: HTMLElement): ReadonlyMap<string, Box> {
  return windows.get(log)?.undrawnBoxes() ?? new Map();
}

/**
 * Where the view's top edge stands, in px into the `rows` laid out at their `tops`: at its `anchor` row, or at the end
 * of a list `view` px tall when it has none, or `lastY` (its last scroll) when the anchor row is gone.
 */
function viewTop(
  { tops, index }: Pick<Drawn, "tops" | "index">,
  anchor: RowAnchor | null,
  lastY: number,
  view: number,
): number {
  if (anchor === null) {
    return Math.max(0, (tops[tops.length - 1] ?? 0) - view);
  }
  const at = index.get(anchor.key);
  return at === undefined ? lastY : (tops[at] ?? 0) + anchor.offset;
}

/** What a render drew from: the handlers read it between renders. */
type Drawn = {
  readonly rows: readonly WindowRow[];
  readonly keys: readonly string[];
  readonly tops: Float64Array;
  readonly range: RowRange;
  readonly spans: readonly DrawnSpan[];
  /** Each row's index by its key, its nav keys and its cite keys. */
  readonly index: ReadonlyMap<string, number>;
  /** The view's top edge, in px into the list, as this render placed it. */
  readonly top: number;
};

/**
 * Draws only the rows of `rows` near the view of the scroller `view`; `list` is the element holding them. Each drawn row
 * is measured (`measure`, the ref of its element, which carries `WINDOW_ROW_ATTR` and includes the gap above it), and
 * its height is kept in `held.heights` by row key: an undrawn row takes it, or the mean of the measured rows until it was
 * drawn once, so a log mounted again with the same `held` lays out as it was left.
 *
 * The view holds its place by the row it reads (`RowAnchor`): a row above changing height, or a page landing above, moves
 * the scroll by as much, so what the reader sees stays put. A view at its end has no anchor: the window draws the end,
 * which `useStickToBottom` keeps pinned (call it before this hook, so it sets the opening scroll first). `openAt` reads
 * the scroll offset the log opens at (null: its end), as `useStickToBottom` does; a log opening off its end opens on
 * `held.anchor`, the row the last log read, and leaves its own there. `holdPlace` anchors the view where it is even at
 * its end, so a page landing above keeps the rows it shows. A row holding the focus stays drawn wherever the view goes.
 */
export function useTranscriptWindow({
  view,
  list,
  rows,
  held,
  openAt,
}: {
  readonly view: RefObject<HTMLElement | null>;
  readonly list: RefObject<HTMLElement | null>;
  readonly rows: readonly WindowRow[];
  readonly held: HeldWindow;
  readonly openAt: () => number | null;
}): {
  readonly spans: readonly DrawnSpan[];
  readonly tail: number;
  readonly measure: (el: HTMLElement | null) => (() => void) | undefined;
  readonly holdPlace: () => void;
} {
  const [, redraw] = useReducer((n: number) => n + 1, 0);
  const { heights } = held;
  const keys = rows.map((row) => row.key);
  const tops = rowTops(keys, heights, estimateOf(keys, heights));
  // The view's height as last laid out; 0 before the first layout, when the window's height stands in for it.
  const viewHeight = useRef(0);
  // Where the list starts in the scroller's content: the way to the page above sits over it.
  const listTop = useRef(0);
  // The row the view reads; null at the end. Set from where the log opens on the first render, then from each scroll.
  const anchor = useRef<RowAnchor | null | undefined>(undefined);
  // How far into the list the view's top was at the last scroll: the place kept when the anchor row is gone.
  const lastY = useRef(0);
  if (anchor.current === undefined) {
    const opening = openAt();
    lastY.current = opening ?? 0;
    anchor.current = opening === null ? null : (held.anchor ?? anchorAt(keys, tops, opening));
  }
  // The scroll offset as this window last read or set it: another one means something else scrolled the view since.
  const seenTop = useRef<number | null>(null);
  // The row holding the focus, drawn wherever the view goes.
  const focused = useRef<string | null>(null);
  // The view must go to its anchor row, wherever the browser keeps it: a row asked for, or the place held while a page
  // lands above. Until something else scrolls the view.
  const forced = useRef(false);

  const index = new Map<string, number>();
  rows.forEach((row, i) => {
    for (const key of row.citeKeys) {
      index.set(key, i);
    }
    for (const key of row.navKeys) {
      index.set(key, i);
    }
    index.set(row.key, i);
  });
  const height = viewHeight.current || (typeof window === "undefined" ? 800 : window.innerHeight);
  const top = viewTop({ index, tops }, anchor.current, lastY.current, height);
  const range = rangeOf(tops, top, height, overscanOf(height));
  const keep = focused.current === null ? undefined : index.get(focused.current);
  const { spans, tail } = spansOf(tops, range, keep === undefined ? [] : [keep]);
  const drawn = useRef<Drawn | null>(null);
  drawn.current = { index, keys, range, rows, spans, top, tops };

  /**
   * Takes the view's place from its scroll offset now: the reader's scroll, a jump, `useStickToBottom` pinning it, the
   * browser keeping its own anchor. Placed by the rows' heights, which match the layout: every drawn row is measured
   * before paint (`measureDrawn`).
   */
  const takeScroll = useCallback((el: HTMLElement, hold: boolean) => {
    const now = drawn.current;
    if (now === null) {
      return;
    }
    const y = el.scrollTop - listTop.current;
    seenTop.current = el.scrollTop;
    lastY.current = y;
    if (!hold && distanceFromBottom(el) <= STICK_THRESHOLD) {
      anchor.current = null;
      return;
    }
    const at = rowAt(now.tops, y);
    // A page landing above joins its last rows to the first turn, whose key (its first row's) then changes: the view
    // holds on the second turn, above which nothing lands.
    const kept = at === 0 && now.keys.length > 1 ? 1 : at;
    const key = now.keys[kept];
    anchor.current = key === undefined ? null : { key, offset: y - (now.tops[kept] ?? 0) };
  }, []);

  /**
   * Reads the height of every drawn row as laid out now, and keeps each that changed: true when one did. Run after each
   * render, before paint, so a row just drawn is counted at its height before the window places anything by it.
   */
  const measureDrawn = useCallback(
    (rowsEl: HTMLElement) => {
      let changed = false;
      for (const child of rowsEl.children) {
        const key = child.getAttribute(WINDOW_ROW_ATTR);
        const px = child.getBoundingClientRect().height;
        // A log hidden by its pane lays every row out at 0: no height to keep.
        if (key !== null && px > 0 && Math.abs((heights.get(key) ?? -1) - px) >= 0.5) {
          heights.set(key, px);
          changed = true;
        }
      }
      return changed;
    },
    [heights],
  );

  /**
   * Whether the rows drawn reach far enough past the view where it is now; else the window must move. The view is where
   * its anchor row is in the rows as drawn: rows above it that changed height move the scroll by as much (the browser's
   * anchoring or the layout effect), not the place read.
   */
  const stale = useCallback((el: HTMLElement) => {
    const now = drawn.current;
    if (now === null) {
      return false;
    }
    const laidOut = viewHeight.current || el.clientHeight;
    const y = viewTop(now, anchor.current ?? null, lastY.current, laidOut);
    return !covers(now.range, rangeOf(now.tops, y, laidOut, overscanOf(laidOut) / 2));
  }, []);

  // The rows' heights: each drawn row is observed until it unmounts, and a change draws the window again before paint.
  const heightsNow = useRef(heights);
  heightsNow.current = heights;
  const sizes = useRef<ResizeObserver | null>(null);
  const measure = useCallback((el: HTMLElement | null) => {
    // jsdom has none: there every row keeps its estimate.
    if (el === null || typeof ResizeObserver === "undefined") {
      return undefined;
    }
    sizes.current ??= new ResizeObserver((entries) => {
      let changed = false;
      for (const entry of entries) {
        const key = entry.target.getAttribute(WINDOW_ROW_ATTR);
        const px = entry.borderBoxSize[0]?.blockSize ?? entry.contentRect.height;
        // A log hidden by its pane measures every row at 0: no height to keep.
        if (key !== null && px > 0 && Math.abs((heightsNow.current.get(key) ?? -1) - px) >= 0.5) {
          heightsNow.current.set(key, px);
          changed = true;
        }
      }
      if (changed) {
        flushSync(redraw);
      }
    });
    const observer = sizes.current;
    observer.observe(el, { box: "border-box" });
    return () => observer.unobserve(el);
  }, []);
  useEffect(() => () => sizes.current?.disconnect(), []);

  // After each render: put the view on its anchor row, and draw again while the view needs rows the window left out.
  useLayoutEffect(() => {
    const el = view.current;
    const rowsEl = list.current;
    const now = drawn.current;
    if (el === null || rowsEl === null || now === null) {
      return;
    }
    // The log is positioned: the list's offset is its place in the log's content, whatever the scroll.
    listTop.current = rowsEl.offsetTop;
    if (measureDrawn(rowsEl)) {
      // Rows drawn at a height they do not have: draw again from their heights before placing the view by them.
      redraw();
      return;
    }
    if (
      seenTop.current === null &&
      openAt() !== null &&
      held.anchor !== null &&
      now.index.has(held.anchor.key)
    ) {
      // Opening off the end, where the last log of this conversation left the reader: on that row, not at the offset
      // `useStickToBottom` opened at, which rows measured since may have moved.
      anchor.current = held.anchor;
      forced.current = true;
      seenTop.current = el.scrollTop;
      redraw();
      return;
    }
    if (seenTop.current === null || el.scrollTop !== seenTop.current) {
      // Scrolled by something else since (`useStickToBottom` opening or pinning the view, the browser keeping its
      // anchor): its offset says the place.
      forced.current = false;
      takeScroll(el, false);
    } else if (anchor.current !== null && (forced.current || !BROWSER_ANCHORS)) {
      const want = listTop.current + now.top;
      if (Math.abs(el.scrollTop - want) >= 1) {
        // A row kept for the reader: not the view following its end.
        userScrolls(el);
        el.scrollTop = want;
        // Too little content to put the anchor there yet (a log hidden, rows still coming): the view stays where the
        // browser clamped it, and the anchor stays the reader's row, tried again at the next layout.
        seenTop.current = el.scrollTop;
        lastY.current = el.scrollTop - listTop.current;
      }
    }
    if (el.clientHeight !== viewHeight.current) {
      viewHeight.current = el.clientHeight;
      redraw();
    } else if (stale(el)) {
      redraw();
    }
  });

  useEffect(() => {
    const el = view.current;
    if (el === null) {
      return;
    }
    const onScroll = () => {
      if (el.scrollTop === seenTop.current) {
        return;
      }
      forced.current = false;
      takeScroll(el, false);
      if (stale(el)) {
        flushSync(redraw);
      }
    };
    const rowOf = (target: EventTarget | null) =>
      target instanceof Element
        ? (target.closest(`[${WINDOW_ROW_ATTR}]`)?.getAttribute(WINDOW_ROW_ATTR) ?? null)
        : null;
    const onFocusIn = (event: FocusEvent) => {
      focused.current = rowOf(event.target);
    };
    const onFocusOut = (event: FocusEvent) => {
      if (rowOf(event.relatedTarget) !== focused.current) {
        focused.current = null;
      }
    };
    el.addEventListener("scroll", onScroll, { passive: true });
    el.addEventListener("focusin", onFocusIn);
    el.addEventListener("focusout", onFocusOut);
    windows.set(el, {
      reveal: (key) => {
        const now = drawn.current;
        const row = now?.index.get(key);
        const found = row === undefined ? undefined : now?.rows[row];
        if (found === undefined) {
          return false;
        }
        // Moving the view off its end is the reader's doing: `useStickToBottom` lets it go.
        userScrolls(el);
        anchor.current = { key: found.key, offset: -ABOVE };
        forced.current = true;
        // The window sets the scroll from the new anchor, not from the offset it finds.
        seenTop.current = el.scrollTop;
        flushSync(redraw);
        return true;
      },
      undrawnBoxes: () => {
        const now = drawn.current;
        const boxes = new Map<string, Box>();
        if (now === null) {
          return boxes;
        }
        const isDrawn = (i: number) => now.spans.some((span) => span.from <= i && i < span.to);
        now.rows.forEach((row, i) => {
          if (row.navKeys.length === 0 || isDrawn(i)) {
            return;
          }
          // Where each anchored row sits inside its undrawn turn is unknown: spread evenly over the turn.
          const rowTop = now.tops[i] ?? 0;
          const share = ((now.tops[i + 1] ?? rowTop) - rowTop) / row.navKeys.length;
          row.navKeys.forEach((key, j) => {
            boxes.set(key, { height: share, top: listTop.current + rowTop + j * share });
          });
        });
        return boxes;
      },
    });
    return () => {
      el.removeEventListener("scroll", onScroll);
      el.removeEventListener("focusin", onFocusIn);
      el.removeEventListener("focusout", onFocusOut);
      windows.delete(el);
    };
  }, [stale, takeScroll, view]);

  // Leaving, the row the view read is kept for the next log of the conversation: in a layout effect, whose cleanup runs
  // before the layout effects of a log replacing this one in the same commit.
  useLayoutEffect(
    () => () => {
      // A log that drew no row (the conversation not read yet) read no row: the last place stays.
      if ((drawn.current?.rows.length ?? 0) > 0) {
        held.anchor = anchor.current ?? null;
      }
    },
    [held],
  );

  const holdPlace = useCallback(() => {
    const el = view.current;
    if (el !== null) {
      takeScroll(el, true);
      forced.current = true;
    }
  }, [takeScroll, view]);

  return { holdPlace, measure, spans, tail };
}
