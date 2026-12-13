/**
 * Where the conversation's rows sit in its log, for the navigator: each anchored row's offset, the log's heights, the
 * empty gutter left of its reading column. Measured by the view (`measureLog.ts`); what is decided from the boxes
 * is here.
 */
export type Box = { readonly top: number; readonly height: number };

export type LogLayout = {
  /** Each anchored row's box, in the log's scrolled content. */
  readonly boxes: ReadonlyMap<string, Box>;
  /** The log's whole content height. */
  readonly height: number;
  /** The log's visible height. */
  readonly view: number;
  /** The empty width left of the reading column. */
  readonly gutter: number;
};

/** Where the rows the log holds sit in the whole conversation, in session-file lines: the minimap draws the whole. */
export type HeldSpan = {
  /** Lines of the session file above the first line the log holds. */
  readonly above: number;
  /** Lines of the session file. */
  readonly lines: number;
};

/** The whole conversation held: nothing above the log's first row. */
export const ALL_HELD: HeldSpan = { above: 0, lines: 0 };

/**
 * The log pixels the conversation above the log's first row would take, at the density of the rows it holds: `height`
 * over the lines it holds, times the lines above them. 0 when the log holds the whole conversation.
 */
export function heightAbove(height: number, span: HeldSpan): number {
  const held = span.lines - span.above;
  return span.above <= 0 || held <= 0 ? 0 : (height * span.above) / held;
}

/** Whether every row sits where it sat. */
function sameBoxes(a: ReadonlyMap<string, Box>, b: ReadonlyMap<string, Box>): boolean {
  if (a.size !== b.size) {
    return false;
  }
  for (const [key, box] of b) {
    const was = a.get(key);
    if (was === undefined || was.top !== box.top || was.height !== box.height) {
      return false;
    }
  }
  return true;
}

/**
 * `next`, sharing with `prev` what did not move: the boxes themselves when no row moved, the whole layout when nothing
 * changed, so a layout tick that moves nothing re-renders and redraws nothing.
 */
export function settle(prev: LogLayout, next: LogLayout): LogLayout {
  const boxes = sameBoxes(prev.boxes, next.boxes) ? prev.boxes : next.boxes;
  if (
    boxes === prev.boxes &&
    prev.height === next.height &&
    prev.view === next.view &&
    prev.gutter === next.gutter
  ) {
    return prev;
  }
  return boxes === next.boxes ? next : { ...next, boxes };
}

/** Room left above a row the navigator jumps to: the log's own top padding. */
export const ABOVE = 24;

/**
 * The index of the section the reader is in: the last whose row starts at or above the view's top (plus the room a
 * jump leaves), by binary search over the sections' tops in order; 0 above the first.
 */
export function currentIndex(tops: readonly number[], scrollTop: number): number {
  const edge = scrollTop + ABOVE + 1;
  let lo = 0;
  let hi = tops.length - 1;
  let at = 0;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    if ((tops[mid] ?? 0) <= edge) {
      at = mid;
      lo = mid + 1;
    } else {
      hi = mid - 1;
    }
  }
  return at;
}

/** The reading measure in ems of the chat's text, as `--measure-em` sets it by default (`web/src/index.css`). */
const MEASURE_EM = 36;

/**
 * The gutter a log `view` wide, with `padding` each side and text `fontSize` px, would leave left of its rows were they
 * capped at the default reading measure. A Fluid log has no cap and reserves the navigator's column on its left, so the
 * navigator picks its column by this gutter, the one Normal gives, and never reads its own reserve back.
 */
export function fluidGutter(view: number, padding: number, fontSize: number): number {
  return padding + Math.max(0, (view - 2 * padding - MEASURE_EM * fontSize) / 2);
}
