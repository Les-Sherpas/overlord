import { cn } from "cn";
import { useRef, useState } from "react";
import { Tip } from "@/components/atoms/Tooltip";

export type ResizeProps = {
  /**
   * The edge it sits on: `end` when a flexible column lies after it (that edge follows the pointer as the flexible
   * one gives way), else `start`, which a drag to the left widens.
   */
  readonly edge: "start" | "end";
  /** Its width as drawn, px. */
  readonly width: number;
  readonly min: number;
  readonly max: number;
  /** Resize it to this many px (the table keeps it within its bounds and the room). */
  readonly onWidth: (px: number) => void;
  /** A drag starts (true) or ends (false): its widths are kept once it ends, not on every move. */
  readonly onDrag: (on: boolean) => void;
  /** Back to its default width. */
  readonly onReset: () => void;
};

/** How far one arrow key moves a column's edge, px; Shift moves it four times as far. */
const RESIZE_STEP = 8;

/**
 * A ref that reports its element's inner width as it changes. jsdom has no ResizeObserver: there nothing is reported,
 * and the columns are drawn at their widths as held.
 */
export function widthRef(
  set: (px: number) => void,
): (el: HTMLElement | null) => (() => void) | undefined {
  return (el) => {
    if (el === null || typeof ResizeObserver === "undefined") {
      return undefined;
    }
    const observer = new ResizeObserver(() => set(el.clientWidth));
    observer.observe(el);
    return () => observer.disconnect();
  };
}

/**
 * A ref that reports its element's outer height as it changes, and 0 once the element is gone. jsdom has no
 * ResizeObserver: there nothing is reported, the height stays 0.
 */
export function heightRef(
  set: (px: number) => void,
): (el: HTMLElement | null) => (() => void) | undefined {
  return (el) => {
    if (el === null || typeof ResizeObserver === "undefined") {
      return undefined;
    }
    const observer = new ResizeObserver(() => set(el.getBoundingClientRect().height));
    observer.observe(el);
    return () => {
      observer.disconnect();
      set(0);
    };
  };
}

/**
 * A column's resize handle: a strip along its header's edge that a mouse, a finger or a pen drags (the edge follows the
 * pointer), a double-click puts back to its default width, and the keyboard reaches as a separator whose value is the
 * width: Right and Up widen, Left and Down narrow, Home and End go to its bounds. Its line shows while the header row
 * is hovered, and stays lit while it is dragged or focused.
 */
export function ResizeHandle({
  label,
  edge,
  width,
  min,
  max,
  onWidth,
  onDrag,
  onReset,
}: ResizeProps & {
  readonly label: string;
}) {
  const from = useRef<{ readonly x: number; readonly width: number; lastX: number } | null>(null);
  const [dragging, setDragging] = useState(false);
  const sign = edge === "end" ? 1 : -1;
  const stop = () => {
    if (from.current !== null) {
      from.current = null;
      setDragging(false);
      onDrag(false);
    }
  };
  return (
    <Tip text="Drag to resize; double-click for its default width">
      {/* biome-ignore lint/a11y/useSemanticElements: an `hr` takes no focus nor keys; a focusable separator is the ARIA window splitter. */}
      <div
        aria-label={`Resize ${label}`}
        aria-orientation="vertical"
        aria-valuemax={max}
        aria-valuemin={min}
        aria-valuenow={width}
        className={cn(
          "absolute inset-y-0 z-[1] w-2 cursor-col-resize touch-none outline-none select-none pointer-coarse:w-5",
          "after:absolute after:inset-y-1.5 after:w-0.5 after:rounded-full after:transition-colors",
          "group-hover/head:after:bg-border hover:after:bg-ring focus-visible:after:bg-ring data-dragging:after:bg-ring",
          edge === "end" ? "right-0 after:right-0" : "left-0 after:left-0",
        )}
        data-dragging={dragging ? "" : undefined}
        onDoubleClick={onReset}
        onKeyDown={(event) => {
          const step = event.shiftKey ? RESIZE_STEP * 4 : RESIZE_STEP;
          const to = {
            ArrowDown: width - step,
            ArrowLeft: width - step,
            ArrowRight: width + step,
            ArrowUp: width + step,
            End: max,
            Home: min,
          }[event.key];
          if (to !== undefined) {
            event.preventDefault();
            onWidth(to);
          }
        }}
        onLostPointerCapture={stop}
        onPointerDown={(event) => {
          if (event.button !== 0) {
            return;
          }
          // No text selection, no scroll: the pointer is the edge's until it lets go.
          event.preventDefault();
          event.currentTarget.setPointerCapture(event.pointerId);
          from.current = { lastX: event.clientX, width, x: event.clientX };
          setDragging(true);
          onDrag(true);
        }}
        onPointerMove={(event) => {
          const start = from.current;
          if (start !== null && event.clientX !== start.lastX) {
            start.lastX = event.clientX;
            onWidth(start.width + sign * (event.clientX - start.x));
          }
        }}
        onPointerUp={stop}
        role="separator"
        tabIndex={0}
      />
    </Tip>
  );
}
