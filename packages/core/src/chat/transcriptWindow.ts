/**
 * The transcript's window: which rows of a long conversation are drawn, and where the rest sit. Only the rows near the
 * view are drawn; every other row takes the height it was last measured at (`heights`, by row key), or the mean of the
 * measured ones until it is drawn once. The DOM wiring (measuring, the scroll, the anchor kept through a page landing
 * above) is the web's `useTranscriptWindow`.
 */

/** A row's height before it was ever drawn, while no row of the conversation was measured yet. */
export const FIRST_ROW_PX = 72;

/** The height an undrawn row is counted at: the mean of the measured rows among `keys`, else `FIRST_ROW_PX`. */
export function estimateOf(keys: readonly string[], heights: ReadonlyMap<string, number>): number {
  let sum = 0;
  let count = 0;
  for (const key of keys) {
    const h = heights.get(key);
    if (h !== undefined) {
      sum += h;
      count += 1;
    }
  }
  return count === 0 ? FIRST_ROW_PX : sum / count;
}

/** Each row's top in the list, `tops[i]`, and the list's height, `tops[keys.length]`. */
export function rowTops(
  keys: readonly string[],
  heights: ReadonlyMap<string, number>,
  estimate: number,
): Float64Array {
  const tops = new Float64Array(keys.length + 1);
  for (let i = 0; i < keys.length; i += 1) {
    tops[i + 1] = (tops[i] ?? 0) + (heights.get(keys[i] ?? "") ?? estimate);
  }
  return tops;
}

/** The row holding `y` (the last whose top is at or above it), clamped to the rows there are; -1 when there are none. */
export function rowAt(tops: Float64Array, y: number): number {
  const rows = tops.length - 1;
  if (rows <= 0) {
    return -1;
  }
  let lo = 0;
  let hi = rows - 1;
  let at = 0;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    if ((tops[mid] ?? 0) <= y) {
      at = mid;
      lo = mid + 1;
    } else {
      hi = mid - 1;
    }
  }
  return at;
}

/** A run of rows, `from` up to but not including `to`. */
export type RowRange = { readonly from: number; readonly to: number };

/** The rows any part of which lies within `overscan` px of the view `[top, top + view]`; empty when there are none. */
export function rangeOf(tops: Float64Array, top: number, view: number, overscan: number): RowRange {
  const first = rowAt(tops, top - overscan);
  if (first < 0) {
    return { from: 0, to: 0 };
  }
  const last = rowAt(tops, top + view + overscan);
  return { from: first, to: last + 1 };
}

/** Whether `outer` holds every row of `inner`. */
export function covers(outer: RowRange, inner: RowRange): boolean {
  return outer.from <= inner.from && inner.to <= outer.to;
}

/** A run of drawn rows and the height of the undrawn rows between it and the run before it (or the list's top). */
export type DrawnSpan = RowRange & { readonly skip: number };

/**
 * The runs to draw: the window `range`, and each row of `kept` outside it (a row holding the focus), in order, each with
 * the height of the undrawn rows before it. `tail` is the height of the undrawn rows after the last run.
 */
export function spansOf(
  tops: Float64Array,
  range: RowRange,
  kept: readonly number[],
): { readonly spans: readonly DrawnSpan[]; readonly tail: number } {
  const rows = tops.length - 1;
  const runs: RowRange[] = range.to > range.from ? [range] : [];
  for (const row of kept) {
    if (row >= 0 && row < rows && (row < range.from || row >= range.to)) {
      runs.push({ from: row, to: row + 1 });
    }
  }
  runs.sort((a, b) => a.from - b.from);
  const spans: DrawnSpan[] = [];
  let end = 0;
  for (const run of runs) {
    spans.push({ ...run, skip: (tops[run.from] ?? 0) - (tops[end] ?? 0) });
    end = run.to;
  }
  return { spans, tail: (tops[rows] ?? 0) - (tops[end] ?? 0) };
}

/**
 * Where the view stands in the list, held by the row it reads: the row `key` holding the view's top edge and how far below
 * that row's top the edge is. Kept through rows changing height or landing above, so the reader's place does not move.
 */
export type RowAnchor = { readonly key: string; readonly offset: number };

/**
 * What a log keeps of its window when it leaves, for the next log of the same conversation: its rows' heights by row
 * key, as last measured (the log fills the map as it draws), and the row its view read when it left the end (null while
 * it followed the end, or before it ever left). A log opening off its end opens on that row, whatever the heights did
 * meanwhile.
 */
export type HeldWindow = {
  readonly heights: Map<string, number>;
  anchor: RowAnchor | null;
};

/** The anchor of a view whose top edge is `y` px into the list; null when the list has no rows. */
export function anchorAt(
  keys: readonly string[],
  tops: Float64Array,
  y: number,
): RowAnchor | null {
  const row = rowAt(tops, y);
  const key = keys[row];
  return key === undefined ? null : { key, offset: y - (tops[row] ?? 0) };
}
