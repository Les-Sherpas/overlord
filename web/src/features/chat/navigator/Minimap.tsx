import type { NavKind, NavLine, NavMark } from "@overlord/core/chat/navigator/entries";
import type { LogLayout } from "@overlord/core/chat/navigator/layout";
import type { MinimapLook } from "@overlord/core/reading/reading";
import { cn } from "cn";
import {
  type KeyboardEvent,
  type PointerEvent,
  type RefObject,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { TooltipAt } from "@/components/atoms/Tooltip";
import { userScrolls } from "../useStickToBottom";
import { KIND_STYLE } from "./kinds";
import { drawLook, type Palette } from "./looks";

/**
 * The minimap's width, in pixels: the narrowest it draws at (an 8 px marker lane and a short body), and the widest it
 * grows to in a wide gutter, an 87 px body that reads as text at 1x. Never wider than the gutter leaves before the
 * reading column, so it stays a margin strip beside the text, never a second column.
 */
export const MINIMAP_MIN = 24;
export const MINIMAP_MAX = 100;
/**
 * Map pixels per log pixel, whatever the column's height or the conversation's length, as VS Code's proportional
 * minimap: a log about 700 px tall (a 900 px window less the header and the composer) is a 70 px cursor, and a 24 px
 * line of chat text is 2.4 px of map, about one of the drawn lines (2 px on a 3 px pitch), VS Code's own ratio.
 */
export const MAP_SCALE = 0.1;
/** The cursor's least height, in map pixels: a short log's view stays a box the pointer can take. */
export const CURSOR_MIN = 24;
/** The pixels a wheel's line counts for, when it counts lines (Firefox) rather than pixels. */
const WHEEL_LINE = 40;

/** Drawn first to last, so a problem or an ask is never hidden under an update. */
const ORDER: readonly NavKind[] = [
  "update",
  "user",
  "question",
  "decision",
  "done",
  "ask",
  "problem",
];

/** Glyphs and short-row washes can extend past the row: leave 8 px plus stroke and snapping room. */
const PAINT_MARGIN = 10;

type IndexedMark = {
  readonly mark: NavMark;
  readonly top: number;
  readonly bottom: number;
  readonly paintOrder: number;
  furthestBottom: number;
};

/** Index the measured marks when layout or kind changes, not when the viewport moves. */
function indexMarks(marks: readonly NavMark[], boxes: LogLayout["boxes"]): IndexedMark[] {
  const rows: IndexedMark[] = [];
  for (const [i, mark] of marks.entries()) {
    const box = boxes.get(mark.key);
    if (box !== undefined) {
      rows.push({
        bottom: box.top + box.height,
        furthestBottom: 0,
        mark,
        paintOrder: ORDER.indexOf(mark.kind) * marks.length + i,
        top: box.top,
      });
    }
  }
  rows.sort((a, b) => a.top - b.top);
  let bottom = Number.NEGATIVE_INFINITY;
  for (const row of rows) {
    bottom = Math.max(bottom, row.bottom);
    row.furthestBottom = bottom;
  }
  return rows;
}

/** Find the rows touching the canvas, then paint that slice in the original kind and row order. */
function visibleMarks(rows: readonly IndexedMark[], shift: number, column: number): NavMark[] {
  const from = (shift - PAINT_MARGIN) / MAP_SCALE;
  const to = (shift + column + PAINT_MARGIN) / MAP_SCALE;
  let low = 0;
  let high = rows.length;
  while (low < high) {
    const mid = (low + high) >>> 1;
    // A tall row can start well above the viewport and still cross it, even when another row overlaps it.
    if ((rows[mid]?.furthestBottom ?? from) < from) {
      low = mid + 1;
    } else {
      high = mid;
    }
  }
  const visible: IndexedMark[] = [];
  for (let i = low; i < rows.length; i++) {
    const row = rows[i];
    if (row === undefined || row.top > to) {
      break;
    }
    if (row.bottom >= from) {
      visible.push(row);
    }
  }
  return visible.sort((a, b) => a.paintOrder - b.paintOrder).map((row) => row.mark);
}

/** Where the map stands for a log scrolled to `scrollTop`, in a column `column` tall; all in map pixels. */
export type MapView = {
  /** How far the map is scrolled: the log's top sits this far above the column's top. */
  readonly shift: number;
  /** The cursor's top in the column. */
  readonly top: number;
  /** The cursor's height: what the log shows, at least `CURSOR_MIN`. */
  readonly height: number;
};

/** The map's height and how far its cursor travels: the scroll range at `MAP_SCALE`, then the cursor. */
function extentOf(layout: Pick<LogLayout, "height" | "view">) {
  const max = Math.max(0, layout.height - layout.view);
  const height = Math.max(CURSOR_MIN, layout.view * MAP_SCALE);
  return { extent: max * MAP_SCALE + height, height, max };
}

/** The map of `layout` is at least as tall as a column `column` high: no empty space below it. */
export function mapFillsColumn(
  layout: Pick<LogLayout, "height" | "view">,
  column: number,
): boolean {
  return extentOf(layout).extent >= column;
}

/**
 * The map for `layout` scrolled to `scrollTop` in a column `column` tall. A map that fits sits at the column's top, the
 * cursor over what the log shows. A taller one scrolls as VS Code's does: its shift follows the log's scroll ratio, so
 * the cursor runs from the column's top (log at its top) to its bottom (log at its end) and never leaves it.
 */
export function mapView(
  layout: Pick<LogLayout, "height" | "view">,
  scrollTop: number,
  column: number,
): MapView {
  const { extent, height, max } = extentOf(layout);
  const ratio = max === 0 ? 0 : withinLog(scrollTop, max) / max;
  const shift = extent <= column ? 0 : ratio * (extent - column);
  return { height, shift, top: scrollTop * MAP_SCALE - shift };
}

/** The log scroll that puts the cursor's top at `top` in the column: `mapView`'s inverse, for a drag. */
export function scrollForCursor(
  layout: Pick<LogLayout, "height" | "view">,
  top: number,
  column: number,
): number {
  const { extent, height, max } = extentOf(layout);
  if (extent <= column) {
    return withinLog(top / MAP_SCALE, max);
  }
  const travel = column - height;
  return travel <= 0 ? 0 : withinLog((top / travel) * max, max);
}

/** The log scroll that centres the view on what the map draws at `y` in the column, the map shifted by `shift`. */
export function scrollForPoint(
  layout: Pick<LogLayout, "height" | "view">,
  y: number,
  shift: number,
): number {
  const max = Math.max(0, layout.height - layout.view);
  return withinLog((y + shift) / MAP_SCALE - layout.view / 2, max);
}

/** The scroll position a slider key moves by, in log pixels; undefined for a key it does not take. */
export function sliderStep(key: string, view: number, max: number): number | undefined {
  return {
    ArrowDown: view / 10,
    ArrowUp: -view / 10,
    End: max,
    Home: -max,
    PageDown: view,
    PageUp: -view,
  }[key];
}

/** The section a map pixel `y` (from the log's top) is in, the last whose top is at or above it; -1 above the first. */
export function sectionAt(tops: readonly number[], y: number): number {
  const at = y / MAP_SCALE;
  let found = -1;
  for (let i = 0; i < tops.length; i++) {
    if ((tops[i] ?? 0) <= at) {
      found = i;
    }
  }
  return found;
}

/** The log pixels a wheel moves: its delta counts pixels, lines or pages (`deltaMode` 0, 1, 2). */
export function wheelPixels(deltaY: number, deltaMode: number, view: number): number {
  return deltaY * ([1, WHEEL_LINE, view][deltaMode] ?? 1);
}

/** How far down the log the view is, in percent; the whole of a log that fits (`max` 0) is in view. */
export function sliderPercent(scrollTop: number, max: number): number {
  return max === 0 ? 100 : Math.round((scrollTop / max) * 100);
}

/** `scroll` kept inside the log, `0` through `max`. */
function withinLog(scroll: number, max: number): number {
  return Math.min(max, Math.max(0, scroll));
}

/** The colours the canvas draws in, read off the page's tokens. */
function colours(): Palette {
  const style = getComputedStyle(document.documentElement);
  const read = (name: string) => style.getPropertyValue(name).trim();
  const of = (kind: Exclude<NavKind, "update">) => read(KIND_STYLE[kind].css);
  return {
    ink: read("--muted-foreground"),
    kinds: {
      ask: of("ask"),
      decision: of("decision"),
      done: of("done"),
      user: of("user"),
      problem: of("problem"),
      question: of("question"),
      update: read("--muted-foreground"),
    },
  };
}

/** The theme's colours, read again whenever `<html>`'s class (the theme) changes. */
function useColours(): Palette {
  const [palette, setPalette] = useState(colours);
  useEffect(() => {
    const watch = new MutationObserver(() => setPalette(colours()));
    watch.observe(document.documentElement, {
      attributeFilter: ["class", "style"],
      attributes: true,
    });
    return () => watch.disconnect();
  }, []);
  return palette;
}

/**
 * The cursor over what the log shows, always drawn: a translucent fill over the marks (never hiding them) with a 1 px
 * edge, so it reads at a glance on any map; a step stronger on hover and again while held.
 */
const VIEW_BOX =
  "rounded-[3px] border border-foreground/45 bg-foreground/20 hover:bg-foreground/28 active:bg-foreground/36";

/** The height of the column `box` stands in, followed as it resizes; 0 until measured. */
function useColumnHeight(box: RefObject<HTMLDivElement | null>): number {
  const [column, setColumn] = useState(0);
  useEffect(() => {
    const el = box.current;
    if (el === null) {
      return;
    }
    const sizes = new ResizeObserver(() => setColumn(el.clientHeight));
    sizes.observe(el);
    setColumn(el.clientHeight);
    return () => sizes.disconnect();
  }, [box]);
  return column;
}

/**
 * The marks drawn on `canvas`, `width` by `column` CSS pixels at the device's ratio, in `look`, scrolled up by `shift`:
 * redrawn when one of them changes, and only then.
 */
function useMapDrawing(
  canvas: RefObject<HTMLCanvasElement | null>,
  {
    boxes,
    column,
    look,
    marks,
    palette,
    shift,
    width,
  }: {
    readonly boxes: LogLayout["boxes"];
    readonly column: number;
    readonly look: MinimapLook;
    readonly marks: readonly NavMark[];
    readonly palette: Palette;
    readonly shift: number;
    readonly width: number;
  },
): void {
  const rows = useMemo(() => indexMarks(marks, boxes), [marks, boxes]);
  useEffect(() => {
    const el = canvas.current;
    if (el === null || column === 0) {
      return;
    }
    const ratio = globalThis.devicePixelRatio ?? 1;
    const pixels = Math.round(width * ratio);
    const height = Math.round(column * ratio);
    if (el.width !== pixels || el.height !== height) {
      el.width = pixels;
      el.height = height;
    }
    const context = el.getContext("2d");
    if (context === null) {
      return;
    }
    context.setTransform(ratio, 0, 0, ratio, 0, 0);
    drawLook(look, {
      boxes,
      column,
      context,
      marks: visibleMarks(rows, shift, column),
      offset: -shift,
      palette,
      ratio,
      scale: MAP_SCALE,
      width,
    });
  }, [canvas, rows, boxes, column, shift, palette, look, width]);
}

/**
 * The rows the log holds in miniature, at `MAP_SCALE`: each row a mark at its place, in its kind's colour, drawn in one
 * of two looks (`looks.ts`), each moment's kind a shape in the lane at the right as well as a colour; the cursor over it
 * is what the log shows. A map taller than the column scrolls with the log (`mapView`); older rows the log loads extend
 * it at the top. Drag the cursor to scroll, or press the map to centre the log on what is drawn there; the wheel scrolls
 * the log. From the keyboard the cursor is a slider: the arrows move a tenth of the view, Page Up and Page Down a view,
 * Home and End the ends. A map shorter than its column while the log holds only the conversation's latest pages asks
 * for the page above (`loadEarlier`) until it fills the column or holds the conversation's start.
 */
export function Minimap({
  log,
  layout,
  marks,
  sections,
  titles,
  current,
  scrollTop,
  look = "code",
  className,
  width,
  loadEarlier,
}: {
  readonly log: RefObject<HTMLElement | null>;
  readonly layout: LogLayout;
  readonly marks: readonly NavMark[];
  readonly sections: readonly NavLine[];
  /** Each section's title, by section index. */
  readonly titles: readonly string[];
  /** The section the reader is in, its index: the one the contents mark. */
  readonly current: number;
  readonly scrollTop: number;
  /** How the marks and the box are drawn. */
  readonly look?: MinimapLook | undefined;
  readonly className?: string;
  /** The column's width, `MINIMAP_MIN` to `MINIMAP_MAX`. */
  readonly width: number;
  /** Reads the page above what the log holds; given only while there is one and none is being read. */
  readonly loadEarlier?: (() => void) | undefined;
}) {
  const box = useRef<HTMLDivElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const [hover, setHover] = useState<{ y: number; title: string } | null>(null);
  const drag = useRef<number | null>(null);
  const palette = useColours();
  const column = useColumnHeight(box);
  const view = mapView(layout, scrollTop, column);
  const shift = view.shift;

  // The log's heights are read live, not from `layout`: a page that just landed is in the DOM, measured into `layout`
  // only a frame later, and a stale `layout` would ask for one page too many. `loadEarlier` comes back once the page
  // landed, so this asks again until the map fills the column (a taller column asks again too).
  // biome-ignore lint/correctness/useExhaustiveDependencies: `layout` changing is the log's rows moving, when the map may have shrunk below the column.
  useEffect(() => {
    const el = log.current;
    if (loadEarlier === undefined || el === null || column === 0) {
      return;
    }
    if (!mapFillsColumn({ height: el.scrollHeight, view: el.clientHeight }, column)) {
      loadEarlier();
    }
  }, [loadEarlier, log, column, layout]);

  // The marks: redrawn when the rows move, the column or the theme change, and when the map scrolls (`shift`); a map
  // that fits never scrolls, so the log's scroll moves only the cursor. `boxes` is the same map until a row moves
  // (`settle`), so a layout tick that moves nothing draws nothing.
  const boxes = layout.boxes;
  useMapDrawing(canvas, { boxes, column, look, marks, palette, shift, width });

  const max = Math.max(0, layout.height - layout.view);
  const tops = useMemo(() => sections.map((s) => boxes.get(s.key)?.top ?? 0), [sections, boxes]);

  const down = (event: PointerEvent<HTMLDivElement>) => {
    const el = log.current;
    if (event.button !== 0 || el === null) {
      return;
    }
    const y = event.clientY - event.currentTarget.getBoundingClientRect().top;
    if (y >= view.top && y <= view.top + view.height) {
      // On the cursor: it keeps where it was taken.
      drag.current = y - view.top;
    } else {
      // On the map: the log centres on what is drawn there, and a drag goes on from where the cursor lands.
      const scroll = scrollForPoint(layout, y, shift);
      userScrolls(el);
      el.scrollTop = scroll;
      drag.current = y - mapView(layout, scroll, column).top;
    }
    event.currentTarget.setPointerCapture(event.pointerId);
  };
  const moveTo = (event: PointerEvent<HTMLDivElement>) => {
    const y = event.clientY - event.currentTarget.getBoundingClientRect().top;
    const el = log.current;
    if (drag.current !== null && el !== null) {
      userScrolls(el);
      el.scrollTop = scrollForCursor(layout, y - drag.current, column);
    }
    const i = sectionAt(tops, y + shift);
    setHover(i < 0 ? null : { title: titles[i] ?? "", y });
  };
  const key = (event: KeyboardEvent) => {
    const step = sliderStep(event.key, layout.view, max);
    const el = log.current;
    if (step === undefined || el === null) {
      return;
    }
    event.preventDefault();
    userScrolls(el);
    el.scrollTop = withinLog(el.scrollTop + step, max);
  };

  const percent = sliderPercent(scrollTop, max);
  return (
    <div
      className={cn("relative touch-none select-none", className)}
      onPointerDown={down}
      onPointerLeave={() => setHover(null)}
      onPointerMove={moveTo}
      onPointerUp={() => {
        drag.current = null;
      }}
      onLostPointerCapture={() => {
        drag.current = null;
      }}
      onWheel={(event) => {
        const el = log.current;
        if (el !== null) {
          userScrolls(el);
          el.scrollBy({ top: wheelPixels(event.deltaY, event.deltaMode, layout.view) });
        }
      }}
      ref={box}
      style={{ width }}
    >
      <div aria-hidden="true" className="absolute inset-0">
        <canvas ref={canvas} style={{ height: column, width }} />
      </div>
      <div
        aria-label="Conversation minimap"
        aria-orientation="vertical"
        aria-valuemax={100}
        aria-valuemin={0}
        aria-valuenow={percent}
        aria-valuetext={`${percent}%${current < 0 ? "" : `, ${titles[current] ?? ""}`}`}
        className={cn(
          "absolute inset-x-0 cursor-grab outline-none transition-[background-color] duration-100 focus-visible:ring-2 focus-visible:ring-ring active:cursor-grabbing",
          VIEW_BOX,
        )}
        onKeyDown={key}
        role="slider"
        style={{ height: view.height, top: view.top }}
        tabIndex={0}
      />
      {hover === null || hover.title === "" ? null : (
        <TooltipAt at={{ left: width, top: hover.y }} side="right">
          {hover.title}
        </TooltipAt>
      )}
    </div>
  );
}
