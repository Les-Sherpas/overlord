/**
 * Column widths as a list table draws them. A column that declares a `size` is sized: it is drawn that wide (the
 * reader's own width when they resized it), and resizes unless it says `enableResizing: false`. A column with no
 * `size` is flexible: it takes what the sized ones leave, shared with the other flexible ones, never less than its
 * `minSize`. The widths always fit the table: past its room, the resizable columns give way in proportion to what they
 * hold above their minimum, and a resize stops where the flexible columns would go under theirs.
 */

/** A flexible column's floor when it names none, px. */
export const FLEX_MIN = 160;

/** One drawn column as the fit reads it. */
export type SizedColumn = {
  readonly id: string;
  /** Its width as the table holds it: the reader's, else its default, within `min` and `max`. */
  readonly size: number;
  readonly min: number;
  readonly max: number;
  readonly resizable: boolean;
};

/**
 * The widths the sized columns are drawn at, by id, in `room` px (the table's width less the flexible columns' floors
 * and the selection column); null `room` (not measured yet) draws them as held.
 */
export function fitSizes(
  columns: readonly SizedColumn[],
  room: number | null,
): Readonly<Record<string, number>> {
  const held = Object.fromEntries(columns.map((c) => [c.id, c.size]));
  if (room === null) {
    return held;
  }
  const resizable = columns.filter((c) => c.resizable);
  const budget = room - sum(columns.filter((c) => !c.resizable).map((c) => c.size));
  const total = sum(resizable.map((c) => c.size));
  if (total <= budget) {
    return held;
  }
  const slack = sum(resizable.map((c) => c.size - c.min));
  const keep = slack > 0 ? Math.max(0, 1 - (total - budget) / slack) : 0;
  return {
    ...held,
    ...Object.fromEntries(
      resizable.map((c) => [c.id, Math.floor(c.min + (c.size - c.min) * keep)]),
    ),
  };
}

/** The sized columns as a table draws them: their widths fitted (`fitSizes`) to `room`. */
type Layout = {
  readonly columns: readonly SizedColumn[];
  readonly drawn: Readonly<Record<string, number>>;
  readonly room: number | null;
};

/**
 * The width a resize of column `id` to `wanted` px lands on: within its `min` and `max`, and no wider than the room
 * the other columns, as drawn, leave it.
 */
export function clampSize({ columns, drawn, room }: Layout, id: string, wanted: number): number {
  const column = columns.find((c) => c.id === id);
  if (column === undefined) {
    return Math.round(wanted);
  }
  // Every other column as drawn: a fixed one at its size, a resizable one at its fitted width.
  const others = sum(columns.filter((c) => c.id !== id).map((c) => drawn[c.id] ?? c.size));
  const limit = room === null ? column.max : room - others;
  const ceiling = Math.max(column.min, Math.min(column.max, limit));
  return Math.round(Math.min(ceiling, Math.max(column.min, wanted)));
}

function sum(values: readonly number[]): number {
  return values.reduce((a, b) => a + b, 0);
}

/** A sized column's bounds when it names none, px. */
const MIN_SIZE = 48;
const MAX_SIZE = 960;

/** The selection column's width, px (`w-10`). */
const SELECT_WIDTH = 40;

/** One drawn column as the layout reads it: what the table holds of it, and what the page's own definition says. */
export type LeafColumn = {
  readonly id: string;
  /** Its width as the table holds it (the reader's, else its default). */
  readonly held: number;
  readonly resizable: boolean;
  /** The page's own definition: a column with no `size` is flexible. */
  readonly size: number | undefined;
  readonly minSize: number | undefined;
  readonly maxSize: number | undefined;
};

/** The shown columns split into the flexible ones and the sized ones, and the room the sized ones fit in. */
export type ColumnLayout = {
  /** The flexible columns' ids: those with no `size`; the primary one when every column has one. */
  readonly flex: readonly string[];
  /** Where the last flexible column sits among the shown ones. */
  readonly lastFlex: number;
  readonly sized: readonly SizedColumn[];
  /** The px the sized columns fit in: the table's `room` less the selection column and the flexible columns' floors. */
  readonly sizedRoom: number | null;
};

/**
 * Off a phone a sized column (one with a `size`) is drawn at its width fitted to the table's room, and the flexible
 * ones (no `size`; the primary one when every column has one) share what is left. The page's own definitions say
 * which column has a size: TanStack's `columnDef` carries its defaults merged in.
 */
export function layoutColumns(
  leaves: readonly LeafColumn[],
  primary: string | undefined,
  room: number | null,
  selectable: boolean,
): ColumnLayout {
  const flex = leaves.some((c) => c.size === undefined)
    ? leaves.filter((c) => c.size === undefined).map((c) => c.id)
    : leaves.filter((c) => c.id === primary).map((c) => c.id);
  const sized = leaves
    .filter((c) => !flex.includes(c.id))
    .map((c) => {
      // A column narrower than the default floor (a button's) is its own floor.
      const min = c.minSize ?? Math.min(MIN_SIZE, c.size ?? MIN_SIZE);
      const max = c.maxSize ?? MAX_SIZE;
      return {
        id: c.id,
        max,
        min,
        resizable: c.resizable,
        size: Math.min(max, Math.max(min, c.held)),
      };
    });
  const sizedRoom =
    room === null
      ? null
      : room -
        (selectable ? SELECT_WIDTH : 0) -
        leaves.filter((c) => flex.includes(c.id)).reduce((n, c) => n + (c.minSize ?? FLEX_MIN), 0);
  return { flex, lastFlex: leaves.findLastIndex((c) => flex.includes(c.id)), sized, sizedRoom };
}
