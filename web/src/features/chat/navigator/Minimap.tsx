import type { NavKind, NavLine, NavMark } from "@overlord/core/chat/navigator/entries";
import {
  ALL_HELD,
  type HeldSpan,
  heightAbove,
  type LogLayout,
} from "@overlord/core/chat/navigator/layout";
import type { MinimapLook } from "@overlord/core/reading/reading";
import { cn } from "cn";
import { type KeyboardEvent, type PointerEvent, useEffect, useRef, useState } from "react";
import { KIND_STYLE } from "./kinds";
import { drawLook, type Palette } from "./looks";

/**
 * The minimap's width, in pixels: the narrowest it draws at (an 8 px marker lane and a short body), and the widest it
 * grows to in a wide gutter, a 115 px body that reads as text at 1x. Never wider than the gutter leaves before the
 * reading column, so it stays a margin strip beside the text, never a second column.
 */
export const MINIMAP_MIN = 24;
export const MINIMAP_MAX = 128;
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

/**
 * The pixels per log pixel the minimap draws at, for a column `column` high and a conversation `height` log pixels tall
 * (its rows, and the part above them not loaded): the whole conversation over the whole column, a short one stretched as
 * a long one is squeezed, so the map always reaches the bottom of the chat.
 */
export function scaleOf(column: number, height: number): number {
  return height <= 0 ? 0 : column / height;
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

/** Where the box is held, from its top, for a press at `y`: where it was taken on the box, else its middle. */
export function grabOffset(y: number, top: number, view: number): number {
  return y >= top && y <= top + view ? y - top : view / 2;
}

/** The section a map pixel `y` is in, the last whose top is at or above it; -1 above the first. */
export function sectionAt(tops: readonly number[], y: number, scale: number): number {
  const at = y / (scale || 1);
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
const withinLog = (scroll: number, max: number): number => Math.min(max, Math.max(0, scroll));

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
 * The box over what the log shows, as VS Code's minimap slider is: a flat translucent fill, no border, over the marks
 * (never hiding them); a step stronger on hover and again while held.
 */
const VIEW_BOX = "rounded-[3px] bg-foreground/12 hover:bg-foreground/20 active:bg-foreground/28";

/**
 * The whole conversation in miniature: each row a mark at its place, in its kind's colour, drawn in one of two looks
 * (`looks.ts`), each moment's kind a shape in the lane at the right as well as a colour; the box over it is what the log shows. Drag the box, or press anywhere, to scroll there; the wheel
 * scrolls the log. From the keyboard the box is a slider: the arrows move a tenth of the view, Page Up and Page Down a
 * view, Home and End the ends.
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
  held = ALL_HELD,
}: {
  readonly log: HTMLElement | null;
  readonly layout: LogLayout;
  /** Where the log's rows sit in the whole conversation: the part above them is drawn as not loaded. */
  readonly held?: HeldSpan | undefined;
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
}) {
  const box = useRef<HTMLDivElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const [column, setColumn] = useState(0);
  const [hover, setHover] = useState<{ y: number; title: string } | null>(null);
  const drag = useRef<number | null>(null);
  const palette = useColours();
  const unloaded = heightAbove(layout.height, held);
  const scale = scaleOf(column, layout.height + unloaded);
  const offset = unloaded * scale;

  useEffect(() => {
    const el = box.current;
    if (el === null) {
      return;
    }
    const sizes = new ResizeObserver(() => setColumn(el.clientHeight));
    sizes.observe(el);
    setColumn(el.clientHeight);
    return () => sizes.disconnect();
  }, []);

  // The marks: redrawn when the rows move, the column or the theme change; the scroll moves only the box. `boxes` is
  // the same map until a row moves (`settle`), so a layout tick that moves nothing draws nothing.
  const boxes = layout.boxes;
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
    const g = el.getContext("2d");
    if (g === null) {
      return;
    }
    g.setTransform(ratio, 0, 0, ratio, 0, 0);
    const drawn = marks.toSorted((a, b) => ORDER.indexOf(a.kind) - ORDER.indexOf(b.kind));
    drawLook(look, {
      boxes,
      column,
      g,
      marks: drawn,
      offset,
      palette,
      ratio,
      scale,
      width,
    });
  }, [marks, boxes, column, scale, offset, palette, look, width]);

  const view = layout.view * scale;
  const top = offset + scrollTop * scale;
  const max = Math.max(0, layout.height - layout.view);
  const to = (y: number) => {
    if (log !== null && scale > 0) {
      log.scrollTop = withinLog((y - offset) / scale, max);
    }
  };
  const tops = sections.map((s) => boxes.get(s.key)?.top ?? 0);

  const down = (event: PointerEvent<HTMLDivElement>) => {
    if (event.button !== 0) {
      return;
    }
    const y = event.clientY - event.currentTarget.getBoundingClientRect().top;
    // On the box, the box keeps where it was taken; elsewhere it centres there first.
    drag.current = grabOffset(y, top, view);
    to(y - drag.current);
    event.currentTarget.setPointerCapture(event.pointerId);
  };
  const moveTo = (event: PointerEvent<HTMLDivElement>) => {
    const y = event.clientY - event.currentTarget.getBoundingClientRect().top;
    if (drag.current !== null) {
      to(y - drag.current);
    }
    const i = sectionAt(tops, y - offset, scale);
    setHover(i < 0 ? null : { title: titles[i] ?? "", y });
  };
  const key = (event: KeyboardEvent) => {
    const step = sliderStep(event.key, layout.view, max);
    if (step === undefined || log === null) {
      return;
    }
    event.preventDefault();
    log.scrollTop = withinLog(log.scrollTop + step, max);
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
        log?.scrollBy({ top: wheelPixels(event.deltaY, event.deltaMode, layout.view) });
      }}
      ref={box}
      style={{ width }}
    >
      <div aria-hidden="true" className="absolute inset-0">
        <canvas ref={canvas} style={{ height: column, width }} />
      </div>
      {offset > 0 ? (
        // The part of the conversation the log has not loaded: an empty band, the marks below it.
        <div
          aria-hidden="true"
          className="absolute inset-x-0 top-0 rounded-[3px] bg-muted/50"
          data-unloaded=""
          style={{ height: offset }}
        />
      ) : null}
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
        style={{ height: Math.max(8, view), top }}
        tabIndex={0}
      />
      {hover === null || hover.title === "" ? null : (
        <div
          className="pointer-events-none absolute left-full z-10 ml-2 max-w-56 -translate-y-1/2 truncate rounded-md border bg-popover px-2 py-1 text-popover-foreground text-xs shadow-md"
          style={{ top: hover.y }}
        >
          {hover.title}
        </div>
      )}
    </div>
  );
}
