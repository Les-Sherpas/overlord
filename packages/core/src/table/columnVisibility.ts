/** The page widths a column's `from` names, px: Tailwind's `sm`, `md`, `lg`. */
const WIDTHS = { lg: 1024, md: 768, sm: 640 } as const;

/** The window's width bands, narrowest first: `xs` is below `sm` (a phone), each other from its width up. */
const BANDS = ["xs", "sm", "md", "lg"] as const;
export type Band = (typeof BANDS)[number];

/** A wide desktop where there is no window to read (a test, the server). */
export const DEFAULT_WIDTH = WIDTHS.lg;

export function bandOf(width: number): Band {
  if (width >= WIDTHS.lg) {
    return "lg";
  }
  if (width >= WIDTHS.md) {
    return "md";
  }
  return width >= WIDTHS.sm ? "sm" : "xs";
}

/** What column visibility reads of a column: the page's own definition, whatever draws it. */
export type VisibilityColumn<T> = {
  readonly id: string;
  readonly enableHiding?: boolean | undefined;
  readonly accessorFn?: ((row: T, index: number) => unknown) | undefined;
  readonly meta: {
    readonly from?: "sm" | "md" | "lg" | undefined;
    readonly fromRoom?: number | undefined;
    readonly aside?: true | undefined;
    readonly groupOnly?: true | undefined;
    readonly primary?: true | undefined;
  };
};

/** A value with nothing to show: none, an empty string or an empty list. */
export function blank(value: unknown): boolean {
  return (
    value === undefined ||
    value === null ||
    value === "" ||
    (Array.isArray(value) && value.length === 0)
  );
}

/**
 * The columns with nothing to show in any of `rows`. A column a page cannot do without (`enableHiding: false`), the
 * primary one, a grouping-only one and one with no value of its own (a column of row menus) never count. The page's
 * rows, not the search's: a column does not come and go as the reader types.
 */
function emptyColumns<T, C extends VisibilityColumn<T>>(
  columns: readonly C[],
  rows: readonly T[],
): readonly C[] {
  if (rows.length === 0) {
    return [];
  }
  return columns.filter((c) => {
    if (c.enableHiding === false || c.meta.primary === true || c.meta.groupOnly === true) {
      return false;
    }
    const read = c.accessorFn;
    return typeof read === "function" && rows.every((row, i) => blank(read(row, i)));
  });
}

/** Which columns show, and which the window, the rows or the page's own definition force away. */
export type ColumnVisibility<C> = {
  /** Every column off: hidden by the reader or forced, by id. */
  readonly visibility: Readonly<Record<string, boolean>>;
  /** The columns the window hides (a column's `from`, a phone's `aside`). */
  readonly narrow: readonly C[];
  /** The columns with nothing to show in any row. */
  readonly empty: readonly C[];
  /** The ids a phone draws on the row's second line, bar those the reader hid. */
  readonly aside: readonly string[];
  /** The window is below `sm`. */
  readonly phone: boolean;
  /** The columns the reader hid, once `visibility` (all columns' on/off) changes to `next`. */
  readonly hiddenAfter: (next: Readonly<Record<string, boolean>>) => string[];
};

/**
 * Which columns show: none the reader hid in the columns menu (`hidden`), none narrower than the window (a column's
 * `from`), none with nothing to show in any of `rows` (`empty`), never one a phone draws on the row's second line
 * (`aside`), and never a grouping-only column.
 */
export function columnVisibility<T, C extends VisibilityColumn<T>>(
  band: Band,
  columns: readonly C[],
  rows: readonly T[],
  { hidden, room = null }: { readonly hidden: readonly string[]; readonly room?: number | null },
): ColumnVisibility<C> {
  const at = BANDS.indexOf(band);
  const phone = at < BANDS.indexOf("sm");
  const narrow = columns.filter(
    (c) =>
      (c.meta.from !== undefined && at < BANDS.indexOf(c.meta.from)) ||
      (!phone && room !== null && c.meta.fromRoom !== undefined && room < c.meta.fromRoom) ||
      (phone && c.meta.aside === true),
  );
  const aside = phone
    ? columns.filter((c) => c.meta.aside === true && !hidden.includes(c.id)).map((c) => c.id)
    : [];
  const never = columns.filter((c) => c.meta.groupOnly === true);
  const empty = emptyColumns(columns, rows);
  const forced = [...narrow, ...never, ...empty];
  const visibility = Object.fromEntries(
    [...hidden, ...forced.map((c) => c.id)].map((id) => [id, false]),
  );
  return {
    aside,
    empty,
    hiddenAfter: (next) => [
      // A column the window or its emptiness hides keeps the reader's own choice for when it shows again.
      ...hidden.filter((id) => forced.some((c) => c.id === id)),
      ...Object.entries(next)
        .filter(([id, on]) => !on && !forced.some((c) => c.id === id))
        .map(([id]) => id),
    ],
    narrow,
    phone,
    visibility,
  };
}
