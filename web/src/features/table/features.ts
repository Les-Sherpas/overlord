/**
 * The one TanStack Table feature registry every list page shares (`@tanstack/react-table` v9 registers features
 * explicitly): column and global filtering with faceted values for the filter menus, sorting, single-level grouping
 * with its expanded model, column visibility, and column sizing with resizing (a column's `size`, `minSize` and
 * `maxSize` in px, `enableResizing: false` for one that keeps its width; `./sizing` says how widths are drawn).
 * Selection is the table component's own: it acts on rows on screen only.
 */
import {
  type ColumnDef,
  columnFacetingFeature,
  columnFilteringFeature,
  columnGroupingFeature,
  columnResizingFeature,
  columnSizingFeature,
  columnVisibilityFeature,
  createExpandedRowModel,
  createFacetedRowModel,
  createFacetedUniqueValues,
  createFilteredRowModel,
  createGroupedRowModel,
  createSortedRowModel,
  filterFn_includesString,
  globalFilteringFeature,
  type Row,
  type RowData,
  rowExpandingFeature,
  rowSortingFeature,
  sortFn_alphanumeric,
  sortFn_basic,
  sortFn_text,
  tableFeatures,
} from "@tanstack/react-table";
import type { ReactNode } from "react";

/** What a list page's column says about itself beyond TanStack's own definition. */
type ListColumnMeta = {
  /** Its name in the Group, Filter and Columns menus. */
  readonly label: string;
  /**
   * Classes on its `th` and `td`: alignment, padding. Its width is its `size`, but on a phone (below `sm`), where no
   * column resizes, a column that shows there keeps a `max-sm:w-*` width of its own (none: it shares the remainder).
   */
  readonly className?: string;
  /** The narrowest page width it still shows at; a priority column has none. */
  readonly from?: "sm" | "md" | "lg";
  /**
   * The least table width (px, as measured: beside an open panel it is less than the window) it still shows at, off a
   * phone. A column that would not fit its floor leaves, so the primary column keeps its own.
   */
  readonly fromRoom?: number;
  /**
   * On a phone (below `sm`) its cell leaves its column for the row's second line, under the primary cell's text, with
   * the row's other such cells: the table reads as a list there. A cell with no value is left out of the line.
   */
  readonly aside?: true;
  /**
   * The word an `aside` cell carries before it on that second line ("age 20s"), where a bare value would not say what
   * it is, or the row's own word ("closed 14s" for a closed one); without it the line names the column to a screen
   * reader only. A label function may answer "" for a row whose value already says what it is. `Col` types the row; the
   * table calls it with the row it draws.
   */
  readonly foldLabel?: string | ((row: never) => string);
  /**
   * What its two orders mean, as the View menu's Sort says them after its label ("A to Z", "Z to A"; "newest first"):
   * ascending, then descending. "ascending" and "descending" when absent.
   */
  readonly sortWords?: readonly [asc: string, desc: string];
  /**
   * Sorted from its header only: the View menu's Sort leaves it out, its order meaning nothing to a reader (a tag's
   * alphabet).
   */
  readonly headerSortOnly?: true;
  /** The column offers a filter of its distinct values. */
  readonly filter?: true;
  /** The search box looks in it. */
  readonly search?: true;
  /** A column that exists to group or sort by (a band, a lane, an order): never drawn, never offered in the columns menu. */
  readonly groupOnly?: true;
  /**
   * A `groupOnly` column whose value another column's cell draws (the Tasks page's status and progress, drawn in the task
   * cell): the View menu's Sort still offers it, as it would a shown column, though it has no header to click.
   */
  readonly sortInView?: true;
  /** Its header says its label to a screen reader only (a column of row menus). */
  readonly quiet?: true;
  /** Its cell carries the row's action (a link, or the button opening the row's detail); the first shown when none is. */
  readonly primary?: true;
  /**
   * The primary cell's own controls, drawn in its box beside the row's link, never inside it (a chip or a link inside
   * the `<a>` would be invalid HTML, a second tab stop and a doubled click): `primaryAbove` on a line over the link's
   * text, `primaryBelow` on a line under it. In the DOM both follow the link, so a screen reader names the row before its state; a
   * click on their words still reaches the row's link (the row forwards it), their controls take their own. Nothing
   * (null) draws no line. `grouped` is the ids of the columns the table is grouped by, so a part that draws a grouped
   * column's value (a status chip under its status group) leaves it to the group row. `Col` types the row; the table
   * calls it with the row it draws.
   */
  readonly primaryAbove?: (row: never, grouped: readonly string[]) => ReactNode;
  readonly primaryBelow?: (row: never, grouped: readonly string[]) => ReactNode;
  /**
   * Its cell names where the row's link goes (a ticket's session, whose chat the row opens): a click on it follows that
   * link, a modified click opens it in a new tab. Out of the tab order, so the row keeps one control.
   */
  readonly rowLink?: true;
  /** How a value reads in a filter menu and chip; the value itself when absent. */
  readonly valueLabel?: (value: string) => ReactNode;
  /** How a group row of this column names its value; `valueLabel` when absent. */
  readonly groupLabel?: (value: string) => ReactNode;
  /**
   * The table is grouped by this column: its cell then draws nothing under its group row, which already says the
   * value ("on" under ON). A column whose cell says more than the group's value (a todo's every source, grouped by
   * the first) keeps its cell.
   */
  readonly keepWhenGrouped?: true;
};

/** The meta type's phantom value: the registry's `columnMeta` slot types every column's `meta` by it. */
const COLUMN_META: ListColumnMeta = { label: "" };

export const features = tableFeatures({
  columnFilteringFeature,
  globalFilteringFeature,
  columnFacetingFeature,
  rowSortingFeature,
  columnGroupingFeature,
  rowExpandingFeature,
  columnVisibilityFeature,
  columnSizingFeature,
  columnResizingFeature,
  columnMeta: COLUMN_META,
  filteredRowModel: createFilteredRowModel(),
  facetedRowModel: createFacetedRowModel(),
  facetedUniqueValues: createFacetedUniqueValues(),
  sortedRowModel: createSortedRowModel(),
  groupedRowModel: createGroupedRowModel(),
  expandedRowModel: createExpandedRowModel(),
  filterFns: { includesString: filterFn_includesString },
  sortFns: { alphanumeric: sortFn_alphanumeric, basic: sortFn_basic, text: sortFn_text },
});

export type Features = typeof features;

/** A list page's column over rows of `T`. */
export type Col<T extends RowData> = ColumnDef<Features, T, unknown> & {
  /** Its stable id: the URL, the filters and the stored column choices name it. */
  readonly id: string;
  readonly meta: Omit<ListColumnMeta, "foldLabel" | "primaryAbove" | "primaryBelow"> & {
    readonly foldLabel?: string | ((row: T) => string);
    readonly primaryAbove?: (row: T, grouped: readonly string[]) => ReactNode;
    readonly primaryBelow?: (row: T, grouped: readonly string[]) => ReactNode;
  };
};

/**
 * The filter every filterable column uses: the row's value is one of the chosen values, or, for a value that is a list
 * (a todo's channels), any of its items is.
 */
export function oneOf<T extends RowData>(
  row: Row<Features, T>,
  id: string,
  chosen: unknown,
): boolean {
  if (!Array.isArray(chosen)) {
    return true;
  }
  const value: unknown = row.getValue(id);
  const values = Array.isArray(value) ? value : [value];
  return values.some((v) => chosen.includes(String(v ?? "")));
}
