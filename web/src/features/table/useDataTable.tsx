"use no memo";

// TanStack Table keeps its state in a store and hands back the same table object every render: the React compiler
// would memoize what the builder methods (`getRowModel`, `getIsSorted`…) returned and draw a stale table.

import { flattenRows, pageFilters, setColumnFilter } from "@overlord/core/table/filters";
import { useRowSelection } from "@overlord/core/table/selection";
import type { SortKey, View } from "@overlord/core/table/view";
import { viewTableOptions } from "@overlord/core/table/viewOptions";
import { functionalUpdate, type RowData, useTable } from "@tanstack/react-table";
import { cn } from "cn";
import { type ReactNode, useState } from "react";
import { useHotkeys } from "react-hotkeys-hook";
import { AnimatedList, type ListMotion, NO_MOTION } from "@/components/ui/animated-list";
import { Checkbox } from "@/components/ui/checkbox";
import { useIsMobile } from "@/components/ui/use-mobile";
import { pageOwns } from "@/lib/keys";
import { useStoredList } from "@/lib/storage";
import { columnWidths, useStoredWidths } from "./columnWidths";
import type { SecondaryTool } from "./compact";
import { type Col, features } from "./features";
import { type Facets, FilteredLine, heldFilters } from "./filters";
import { HeaderCell, measureHead, STUCK_HEAD } from "./header";
import { NoRows } from "./NoRows";
import { heightRef } from "./ResizeHandle";
import { BodyRow, GroupRow, type RowOptions } from "./rows";
import { SelectionBar } from "./SelectionBar";
import { useColumnVisibility } from "./state";
import type { TableEmptyContent } from "./TableEmpty";
import { Toolbar } from "./Toolbar";

/**
 * A list page's table, as its two parts: `toolbar` (search, column filters as chips, + Filter, the count, View with
 * Sort, Group by and the columns), which the page draws in its header, and `body`, the one full-width table. The view
 * (search, filters, sort, grouping) is held by the page, which keeps it in the URL. Every sortable header cycles its
 * sort on click (shift-click adds a key); a filterable one opens its values from a funnel; View's Sort sets one column's
 * order, or the page's own (`defaultSort`). Grouped, each group row names its
 * value and count and folds on click, the folds remembered per browser (`defaultFolded` on a first visit). A column's
 * `from` hides it below that width, and a column empty in every row hides itself; on a phone an `aside` column's cell
 * moves to a line under the primary cell's text and the header row is said to screen readers only, so the table reads
 * as a list and only the page's header and a group row stick; the columns menu hides the rest, also
 * remembered. A row with a `rowLink` carries it on a link in its primary cell (the column marked `primary`, else the
 * first shown): the row's page, or its panel beside the table; a click elsewhere on the row follows it too. `selectable` adds a checkbox per row (shift-click selects
 * a range) and, while any is checked, a floating bar with `bulk` and Clear; Escape clears it. `subRows` nests rows under a
 * row, drawn right under it and kept by a search or filter that holds one of them; `counted` says which rows the count
 * beside the filters counts.
 */
/** The page's own starting points, before the reader changes them (each then remembered per browser or in the URL). */
export type TableDefaults = {
  /** Group row ids (`<column>:<value>`) folded on a first visit. */
  readonly folded?: readonly string[];
  /** The columns that start hidden until the reader shows them from the columns menu; their own choice then wins. */
  readonly hidden?: readonly string[];
  /** The page's own order, its view's sort with nothing in the URL: what View's Sort → Default sets. */
  readonly sort?: readonly SortKey[];
};

/** What the page puts in the table's toolbar beside its own controls. */
export type TableToolbarOptions<T extends RowData> = {
  readonly searchLabel: string;
  /** The page's own tools in the toolbar, given the rows on screen (Mark seen marks only those). */
  readonly tools?: (onScreen: readonly T[]) => ReactNode;
  /**
   * A page action a phone reaches from the View menu's first row instead of a header button: `tools` then draws
   * nothing on a phone, so the title keeps the line. Everywhere else it is drawn as `tools` is.
   */
  readonly phoneTool?: ReactNode;
  /**
   * Page tools that step into the View menu on a phone (given the rows on screen, as `tools` is): the header's icons
   * the title shares the line with stay few. Elsewhere each is a header button before `tools`.
   */
  readonly secondaryTools?: (onScreen: readonly T[]) => readonly SecondaryTool[];
  /**
   * On a phone the Filter button steps into the View menu (a Filter submenu at its top), freeing a header icon's width
   * for a long title. For a page whose filters are the lesser job; one that triages by filtering (Tasks) keeps its button.
   */
  readonly filterInView?: boolean;
};

/**
 * A list the server pages, filters and sorts: `rows` is one page of `total`, the filter menus' counts are the
 * server's `facets`, and the table neither filters nor sorts the rows itself (it would see only its page). The
 * toolbar then reads the server's total, and Clear filters asks again rather than filtering what it holds. A filter
 * the view holds on a column with no filter menu (a page's tabs) is the page's, never cleared by Clear filters.
 */
export type RemoteRows = {
  /** The workspace holds no row at all (the counts say so), whatever this request's filters leave. */
  readonly empty?: boolean;
  /** What the page says when its own view (a tab) holds no row, with no search or filter of the reader's. */
  readonly none?: TableEmptyContent;
  readonly facets?: Facets | undefined;
  readonly total: number;
  /** The toolbar's count in the page's words ("312 todos · 121 closed hidden"), in place of "312 todos". */
  readonly count?: string;
  /**
   * The page's default filters: an empty result under other filters offers Reset filters back to them (search
   * cleared), and one under these filters says the page's `none`.
   */
  readonly defaults?: View["filters"];
};

export function useDataTable<T extends RowData>({
  name,
  label,
  rows,
  columns,
  rowId,
  view,
  onView,
  groups,
  defaults = {},
  noun,
  selectable = false,
  bulk,
  subRows,
  counted,
  rowOptions = {},
  empty,
  toolbarOptions,
  remote,
  motion,
}: {
  /** The key its folds and hidden columns are kept under in the browser. */
  readonly name: string;
  /** The table's accessible name. */
  readonly label: string;
  readonly rows: readonly T[];
  readonly columns: readonly Col<T>[];
  readonly rowId: (row: T) => string;
  readonly view: View;
  readonly onView: (view: View) => void;
  readonly groups: readonly { readonly id: string; readonly label: string }[];
  readonly defaults?: TableDefaults;
  /** The rows' word for the count beside the filters, as `count` of them reads ("1 todo", "3 sessions"). */
  readonly noun: (count: number) => string;
  readonly selectable?: boolean;
  /**
   * The selection bar's actions on the chosen rows. `all` is true once the reader chose every row the server's view
   * matches (a remote list, its page all checked): the actions then reach past the rows handed here.
   */
  readonly bulk?: (rows: readonly T[], clear: () => void, all: boolean) => ReactNode;
  /** The rows nested under a row, in their order; a search or filter keeps a row that holds a match. */
  readonly subRows?: (row: T) => readonly T[];
  /** Whether the count beside the filters counts a top row (a row standing for a group of others need not). */
  readonly counted?: (row: T) => boolean;
  /** How the data rows are drawn beyond their cells: their link, the current one, their hint, name and tints. */
  readonly rowOptions?: RowOptions<T>;
  /**
   * What the page says in place of the table when no row exists at all. Rows that exist but the search and filters
   * hide all get the table's own empty state: how many are hidden, and Clear filters.
   */
  readonly empty: TableEmptyContent;
  readonly toolbarOptions: TableToolbarOptions<T>;
  /**
   * The rows this page moves when they go and come back (`useListMotion`): a row it marks fades out and the rows after
   * it close up, a restored one opens its gap and holds a tint. Without it no row moves.
   */
  readonly motion?: ListMotion;
  readonly remote?: RemoteRows | undefined;
}): {
  readonly toolbar: ReactNode;
  readonly body: ReactNode;
  /** The ids of the data rows on screen, in the order drawn: what a panel's next and previous step through. */
  readonly order: readonly string[];
  /** The floating selection bar's height, px, while it is on screen (some row is checked and the page has `bulk`
   * actions); 0 while it is not, or before it is measured. */
  readonly selectionHeight: number;
} {
  const {
    folded: defaultFolded = [],
    hidden: defaultHidden = [],
    sort: defaultSort = [],
  } = defaults;
  const { searchLabel, tools, phoneTool, secondaryTools, filterInView = false } = toolbarOptions;
  const [folded, setFolded] = useStoredList(`workspace.table.${name}.folded`, defaultFolded);
  // Every row, nested ones too: a column is empty only when no row at any depth fills it.
  const flat = subRows === undefined ? rows : flattenRows(rows, subRows);
  const {
    aside,
    empty: blankColumns,
    narrow,
    onVisibilityChange,
    phone,
    visibility,
  } = useColumnVisibility(`workspace.table.${name}.hidden`, columns, flat, defaultHidden);
  const stored = useStoredWidths(name);
  const { sizes, setSizes, dragging } = stored;
  const viewed = viewTableOptions(view, onView);
  const table = useTable({
    columns: [...columns],
    data: rows,
    features,
    manualFiltering: remote !== undefined,
    manualSorting: remote !== undefined,
    getColumnCanGlobalFilter: (column) =>
      columns.some((c) => c.id === column.id && c.meta.search === true),
    getRowId: (row) => rowId(row),
    ...(subRows === undefined
      ? {}
      : { filterFromLeafRows: true, getSubRows: (row: T) => [...subRows(row)] }),
    globalFilterFn: "includesString",
    groupedColumnMode: false,
    enableColumnResizing: !phone,
    initialState: { expanded: true },
    onColumnFiltersChange: viewed.onColumnFiltersChange,
    onColumnSizingChange: (updater) =>
      setSizes(functionalUpdate(updater, { ...sizes }), !dragging.current),
    onColumnVisibilityChange: onVisibilityChange,
    onGlobalFilterChange: viewed.onGlobalFilterChange,
    onGroupingChange: viewed.onGroupingChange,
    onSortingChange: viewed.onSortingChange,
    state: { ...viewed.state, columnSizing: { ...sizes }, columnVisibility: visibility },
  });
  const fold = (id: string) =>
    setFolded(folded.includes(id) ? folded.filter((f) => f !== id) : [...folded, id]);
  const leaves = table.getVisibleLeafColumns();
  const primary = (leaves.find((c) => c.columnDef.meta?.primary === true) ?? leaves[0])?.id;
  const span = leaves.length + (selectable ? 1 : 0);
  const { reset, resizeOf, widths } = columnWidths({
    columns,
    leaves,
    phone,
    primary,
    selectable,
    stored,
    table,
  });
  const hideable = table
    .getAllLeafColumns()
    .filter(
      (c) =>
        c.getCanHide() &&
        c.columnDef.meta?.groupOnly !== true &&
        !narrow.some((n) => n.id === c.id),
    );
  // Sort offers what the reader sees: a shown column, or on a phone one folded into the second line.
  const sortable = table
    .getAllLeafColumns()
    .filter(
      (c) =>
        c.getCanSort() &&
        c.columnDef.meta?.groupOnly !== true &&
        c.columnDef.meta?.headerSortOnly !== true &&
        (c.getIsVisible() || aside.includes(c.id)),
    );
  // A phone's list has no header row on screen: the cells fold into a list, so it would only stick a bar over the
  // rows. A table that selects says its Select all in the View menu and the selection bar instead.
  const headless = phone;
  // A server-driven list shows every row it was handed: its own count is the server's total.
  const filtered =
    remote === undefined
      ? table
          .getFilteredRowModel()
          .rows.filter((row) => counted === undefined || counted(row.original)).length
      : remote.total;
  const all = remote?.total ?? (counted === undefined ? rows.length : rows.filter(counted).length);
  const drawn = table
    .getRowModel()
    .rows.filter((row) => !row.getParentRows().some((parent) => folded.includes(parent.id)));
  const onScreen = drawn.filter((row) => !row.getIsGrouped());
  const selection = useRowSelection(
    onScreen.map((r) => r.id),
    remote?.total,
  );
  const { allOn, clear, everything, more, picked, select } = selection;
  // Escape clears the ticks, from a field too, unless something there or a dialog or menu over the page takes the key.
  useHotkeys("escape", () => selection.setPicked([]), {
    enableOnContentEditable: true,
    enableOnFormTags: true,
    enabled: pageOwns,
  });
  // The floating selection bar's height: a page keeps that much room under its last part, so the bar covers no row.
  const [selectionHeight, setSelectionHeight] = useState(0);
  const [measureSelection] = useState(() => heightRef(setSelectionHeight));
  const chosen = onScreen.filter((row) => selection.chosen.includes(row.id));
  const filterable = columns.filter((c) => c.meta?.filter === true).map((c) => c.id);
  // A phone's Filter steps into View (`filterInView`), and the chips with it: a line over the rows says what holds.
  const mobile = useIsMobile();
  const held = filterInView && mobile && drawn.length > 0 ? heldFilters(table, view) : [];
  const toolbar = (
    <Toolbar
      columns={{ empty: blankColumns.map((c) => c.id), hideable, primary, widths: reset }}
      count={{ noun, shown: filtered, text: remote?.count, total: all }}
      filterInView={filterInView}
      groups={groups}
      onView={onView}
      search={{ label: searchLabel, settle: remote !== undefined }}
      served={remote?.facets}
      sort={{ columns: sortable, defaults: defaultSort }}
      table={table}
      tools={{
        phoneTool,
        secondary: secondaryTools?.(onScreen.map((r) => r.original)) ?? [],
        selectAll:
          selectable && phone && bulk !== undefined && !allOn && onScreen.length > 0
            ? { count: onScreen.length, run: () => selection.pickAll(true) }
            : undefined,
      }}
      view={view}
    >
      {tools?.(onScreen.map((r) => r.original))}
    </Toolbar>
  );
  const body = (
    <>
      {held.length === 0 ? null : (
        <FilteredLine
          count={filtered === all ? `${all} ${noun(all)}` : `${filtered} of ${all}`}
          held={held}
          onClear={() => onView({ ...view, filters: pageFilters(view, filterable) })}
        />
      )}
      {drawn.length === 0 ? (
        <NoRows
          empty={empty}
          filterable={filterable}
          noun={noun}
          onView={onView}
          remote={remote}
          total={all}
          view={view}
        />
      ) : (
        // `clip` on both axes, not `auto`: a scroller would hold the sticky column header and group rows to itself, and
        // they would scroll away with the page; clipping only one axis leaves the header's and the last row's square
        // backgrounds over the rounded corners.
        <div
          className="relative shrink-0 overflow-clip rounded-md border bg-card"
          ref={stored.measureRoom}
        >
          <table aria-label={label} className="w-full table-fixed border-collapse text-sm">
            <colgroup>
              {selectable ? <col className={headless ? "w-9" : undefined} /> : null}
              {leaves.map((c) => {
                const width = widths?.[c.id];
                return (
                  <col
                    // A phone's header row is out of the layout (`headless`) and its first row may be a group row
                    // spanning the table: the fixed layout takes each column's own phone width from here.
                    className={headless ? c.columnDef.meta?.className : undefined}
                    data-column={c.id}
                    key={c.id}
                    style={width === undefined ? undefined : { width }}
                  />
                );
              })}
            </colgroup>
            {/* On a phone the header row is said, not drawn: the cells fold into a list there, so it would only stick
                a sort over the rows (View's Sort holds it, and View's Select all the checkbox it carried). */}
            <thead className={headless ? "sr-only" : "bg-card"} ref={measureHead}>
              {table.getHeaderGroups().map((group) => (
                <tr className="group/head" key={group.id}>
                  {selectable ? (
                    <th
                      className={cn("w-10 pl-4 max-sm:w-9 max-sm:pl-3", !headless && STUCK_HEAD)}
                      scope="col"
                    >
                      <Checkbox
                        aria-label="Select all"
                        checked={allOn}
                        indeterminate={chosen.length > 0 && !allOn}
                        onCheckedChange={selection.pickAll}
                      />
                    </th>
                  ) : null}
                  {group.headers.map((header, i) => (
                    <HeaderCell
                      bare={headless}
                      header={header}
                      key={header.id}
                      resize={resizeOf(header.column, i)}
                      served={remote?.facets}
                      setFilter={(id, values) => onView(setColumnFilter(view, id, values))}
                      view={view}
                    />
                  ))}
                </tr>
              ))}
            </thead>
            <AnimatedList as="tbody" motion={motion ?? NO_MOTION}>
              {drawn.map((row) =>
                row.getIsGrouped() ? (
                  <GroupRow
                    headless={headless}
                    fold={fold}
                    folded={folded.includes(row.id)}
                    key={row.id}
                    row={row}
                    span={span}
                    table={table}
                  />
                ) : (
                  <BodyRow
                    aside={aside}
                    key={row.id}
                    onSelect={select}
                    options={rowOptions}
                    primary={primary}
                    row={row}
                    selectable={selectable}
                    tapToSelect={phone}
                    selected={picked.includes(row.id)}
                  />
                ),
              )}
            </AnimatedList>
          </table>
        </div>
      )}
      <SelectionBar
        actions={
          chosen.length === 0 || bulk === undefined
            ? null
            : bulk(
                chosen.map((r) => r.original),
                clear,
                everything,
              )
        }
        measure={measureSelection}
        state={
          chosen.length === 0 || bulk === undefined
            ? null
            : {
                all,
                chosen: chosen.length,
                clear,
                everything,
                more,
                noun,
                pickAll: () => selection.pickAll(true),
                selectAll: phone && !allOn ? onScreen.length : null,
                toggleEverything: selection.toggleEverything,
              }
        }
      />
    </>
  );
  return {
    body,
    order: onScreen.map((r) => r.id),
    selectionHeight: chosen.length > 0 && bulk !== undefined ? selectionHeight : 0,
    toolbar,
  };
}
