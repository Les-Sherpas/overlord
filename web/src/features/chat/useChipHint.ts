import type { RefRange } from "@overlord/core/chat/chips";
import { type PointerEvent, useLayoutEffect, useRef, useState } from "react";

/** Where a chip's hint sits in the box's frame: the chip's place in the chips, and its first line's corner. */
type HintAt = { readonly index: number; readonly left: number; readonly top: number };

/** Where the hint of the chip at `index` goes: over the first line of its mark, in `box`'s frame; null for none. */
function placeOf(
  index: number | null,
  marks: readonly (HTMLElement | null)[],
  box: HTMLElement | null,
): HintAt | null {
  if (index === null || box === null) {
    return null;
  }
  const line = marks[index]?.getClientRects()[0];
  if (line === undefined) {
    return null;
  }
  const origin = box.getBoundingClientRect();
  return { index, left: line.left - origin.left, top: line.top - origin.top };
}

/** Whether two places are the same: the hint set to an equal one would draw again for nothing. */
function samePlace(a: HintAt | null, b: HintAt | null): boolean {
  return (
    a === b ||
    (a !== null && b !== null && a.index === b.index && a.left === b.left && a.top === b.top)
  );
}

/** Whether the point (`x`, `y`) falls on one of the line boxes of a chip's `mark`. */
function holds(mark: HTMLElement | null | undefined, x: number, y: number): boolean {
  return [...(mark?.getClientRects() ?? [])].some(
    (r) => x >= r.left && x <= r.right && y >= r.top && y <= r.bottom,
  );
}

/**
 * The hint of the chip under the pointer, else of the chip the caret sits against while the box has the focus: the
 * `frame` it is placed in, the `marks` (each chip's element in the layer behind the box), and the box's own events
 * that move it. `hinted` is the chip it names; `hintAt` is where it is drawn.
 */
export function useChipHint(refs: readonly RefRange[], caret: number) {
  /** The box and the layer's frame: where a chip's hint is placed from. */
  const frame = useRef<HTMLDivElement>(null);
  const marks = useRef<(HTMLElement | null)[]>([]);
  /** The chip under the pointer, by its place in `refs`. */
  const pointed = useRef<number | null>(null);
  const [focused, setFocused] = useState(false);
  const [hintAt, setHintAt] = useState<HintAt | null>(null);

  /** Shows the hint of the chip at `index` in `refs` (none when null), over its first line. */
  const placeHint = (index: number | null) => {
    const next = placeOf(index, marks.current, frame.current);
    setHintAt((now) => (samePlace(now, next) ? now : next));
  };

  useLayoutEffect(() => {
    const against = focused ? refs.findIndex((r) => r.end === caret || r.start === caret) : -1;
    placeHint(pointed.current ?? (against === -1 ? null : against));
  });

  const onPointerMove = ({ clientX: x, clientY: y }: PointerEvent) => {
    const index = refs.findIndex((_, i) => holds(marks.current[i], x, y));
    pointed.current = index === -1 ? null : index;
    placeHint(pointed.current);
  };
  const onPointerLeave = () => {
    pointed.current = null;
    placeHint(null);
  };

  return {
    frame,
    hinted: hintAt === null ? undefined : refs[hintAt.index],
    hintAt,
    marks,
    onBlur: () => setFocused(false),
    onFocus: () => setFocused(true),
    onPointerLeave,
    onPointerMove,
  };
}
