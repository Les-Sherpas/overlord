"use no memo";

// TanStack Table keeps its state in a store and hands back the same table object every render: the React compiler
// would memoize what the builder methods (`getRowModel`, `getIsSorted`…) returned and draw a stale table.

import { blank } from "@overlord/core/table/columnVisibility";
import type { Cell, RowData } from "@tanstack/react-table";
import { cn } from "cn";
import { ChevronRightIcon } from "lucide-react";
import type { MouseEvent, ReactNode } from "react";
import { AnimatedItem } from "@/components/atoms/AnimatedList";
import { Button } from "@/components/atoms/Button";
import { Checkbox } from "@/components/atoms/Checkbox";
import { followInApp, type InAppLink } from "@/lib/links";
import type { Features } from "./features";
import { valueText } from "./filters";
import type { ListColumn, ListRow, ListTable } from "./listTypes";
import { PrimaryControl } from "./PrimaryControl";

/** The word a column's `aside` cell carries before it on a phone's second line, for its `row` (`foldLabel`). */
function foldLabelOf<T extends RowData>(column: ListColumn<T>, row: T): string | undefined {
  const label = column.columnDef.meta?.foldLabel;
  // `Col<T>` types a label's row as the table's own, which `row` is.
  const word = typeof label === "function" ? (label as (row: T) => string)(row) : label;
  // A label that comes out empty says nothing: the column is named to a screen reader only, as with none.
  return word === "" ? undefined : word;
}

/** A primary-cell part's line (`primaryAbove`, `primaryBelow`) for `row`; nothing when the column draws none. */
function primaryPart<T extends RowData>(
  part: ((row: never, grouped: readonly string[]) => ReactNode) | undefined,
  row: ListRow<T>,
): ReactNode {
  // `Col<T>` types a part's row as the table's own, which `row.original` is.
  const drawn =
    part === undefined
      ? null
      : (part as (row: T, grouped: readonly string[]) => ReactNode)(
          row.original,
          row.getAllCells().flatMap((c) => (c.column.getIsGrouped() ? [c.column.id] : [])),
        );
  return drawn === null || drawn === undefined || drawn === false ? null : drawn;
}

/** Whether a click landed on a control of its own inside the row (a link, a button, a menu), not on the row itself. */
function onControl(event: MouseEvent): boolean {
  const target = event.target instanceof Element ? event.target : null;
  return (
    target?.closest("a, button, input, [role='menuitem'], [role='checkbox']") != null &&
    target !== event.currentTarget
  );
}

/**
 * A group row: spans the table, names the group's value and its count, and folds the group on click. It sticks under
 * the column header while its group scrolls by (under the page's header bar itself when `headless`: no header row is
 * drawn), until the next group's row covers it. A sticky cell leaves the table's collapsed borders behind: its bottom
 * rule is a shadow it carries.
 */
export function GroupRow<T extends RowData>({
  row,
  table,
  span,
  folded,
  fold,
  headless,
}: {
  readonly row: ListRow<T>;
  readonly table: ListTable<T>;
  readonly span: number;
  readonly folded: boolean;
  readonly fold: (id: string) => void;
  readonly headless: boolean;
}) {
  const column = table.getColumn(row.groupingColumnId ?? "");
  const value = String(row.groupingValue ?? "");
  const meta = column?.columnDef.meta;
  const named =
    meta?.groupLabel?.(value) ?? (column === undefined ? value : valueText(column, value));
  return (
    <AnimatedItem as="tr" className="border-t border-border bg-muted" itemKey={row.id} kind="group">
      <td
        className={cn(
          "sticky z-[1] h-8 bg-muted px-2 shadow-[inset_0_-1px_0_var(--color-border)]",
          headless
            ? "top-[calc(var(--page-header,1rem)-1rem)]"
            : "top-[calc(var(--page-header,1rem)-1rem+var(--table-head,0px))]",
        )}
        colSpan={span}
      >
        <Button
          aria-expanded={!folded}
          className="flex items-center gap-2 rounded-sm px-1 text-2xs font-semibold tracking-caps uppercase pointer-coarse:min-h-11"
          onClick={() => fold(row.id)}
          variant="bare"
        >
          <ChevronRightIcon
            aria-hidden="true"
            className={cn(
              "size-4 text-subtle-foreground transition-transform",
              !folded && "rotate-90",
            )}
          />
          {named}
          <span className="font-normal text-muted-foreground tabular-nums">
            {row.subRows.length}
          </span>
        </Button>
      </td>
    </AnimatedItem>
  );
}

/** A row that calls for the owner, by how loudly. */
export type AttentionTone = "destructive" | "warn" | "info";

/** The cursor down the row's first cell and the faint tint under it, so one stuck row reads in a calm table. */
const ATTENTION: Readonly<Record<AttentionTone, string>> = {
  destructive: "bg-destructive-soft/40 [&>td:first-child]:shadow-bar-danger",
  info: "bg-info-soft/40 [&>td:first-child]:shadow-bar-info",
  warn: "bg-warn-soft/40 [&>td:first-child]:shadow-bar-warn",
};

/** A changed row's soft fill, by the tone of what it changed to. */
type FlashTone = "ok" | "warn" | "destructive" | "outline";

const FLASH: Readonly<Record<FlashTone, string>> = {
  destructive: "bg-destructive-soft hover:bg-destructive-soft",
  ok: "bg-ok-soft hover:bg-ok-soft",
  outline: "bg-muted hover:bg-muted",
  warn: "bg-warn-soft hover:bg-warn-soft",
};

/** How a table draws its data rows beyond their cells: each callback is given the row's data. */
export type RowOptions<T extends RowData> = {
  /** The page a row opens; null for a row that opens none. */
  readonly link?: ((row: T) => InAppLink | null) | undefined;
  /** The row whose page is open beside the table (a side panel), by its id: drawn as the current one. */
  readonly current?: string | null | undefined;
  /**
   * What a row's control does or is beyond the cell text it wraps, which names it: screen readers hear it after the
   * name ("Open w1's chat"). Null when there is nothing to add.
   */
  readonly hint?: ((row: T) => string | null) | undefined;
  /** What a row's checkbox names it by ("Select Renew the domain"); without it, every checkbox reads "Select". */
  readonly name?: ((row: T) => string) | undefined;
  /**
   * The tone a row tints in while a live update's change to it is fresh (`useLiveChanges`); undefined for a row that
   * is not marked. The tint fades with the mark.
   */
  readonly flash?: ((row: T) => FlashTone | undefined) | undefined;
  /**
   * How loudly a row calls for the owner while it stays true (stopped, stuck, waiting on a form): a hairline cursor
   * down the row's left edge and a faint tint in that tone. Undefined for a row that is fine, which stays neutral.
   */
  readonly attention?: ((row: T) => AttentionTone | undefined) | undefined;
};

/**
 * A column the table is grouped by says its value on the group row: its cell draws nothing under it, unless it says
 * more than that value (`keepWhenGrouped`) or carries the row's control.
 */
function isQuiet<T extends RowData>(cell: Cell<Features, T, unknown>, primary: string | undefined) {
  return (
    cell.column.getIsGrouped() &&
    cell.column.id !== primary &&
    cell.column.columnDef.meta?.keepWhenGrouped !== true
  );
}

/**
 * The cells a phone draws on a line under the primary cell's text. A cell its column draws as nothing (a status its
 * group already says) is left out of the line, as a blank one is.
 */
function secondLineCells<T extends RowData>(
  row: ListRow<T>,
  aside: readonly string[],
  primary: string | undefined,
) {
  return row
    .getAllCells()
    .filter(
      (cell) =>
        aside.includes(cell.column.id) && !isQuiet(cell, primary) && !blank(cell.getValue()),
    )
    .map((cell) => ({ cell, drawn: drawCell(cell) }))
    .filter(({ drawn }) => drawn !== null && drawn !== undefined && drawn !== false);
}

/** A row's look from its state: the hover and focus rule of its control, then the tints, selection and flash. */
function rowClassName({
  hasLink,
  attention,
  selected,
  current,
  flash,
}: {
  readonly hasLink: boolean;
  readonly attention: AttentionTone | undefined;
  readonly selected: boolean;
  readonly current: boolean;
  readonly flash: FlashTone | undefined;
}): string {
  return cn(
    "border-b border-border-faint last:border-0",
    hasLink && "cursor-pointer hover:bg-muted/70 has-[[data-primary]:focus-visible]:bg-muted/70",
    !hasLink && "outline-none focus:bg-muted/70",
    attention !== undefined && ATTENTION[attention],
    attention !== undefined && "[&_.text-subtle-foreground]:text-muted-foreground",
    // After the attention tint, so a selected loud row still shows it is selected.
    selected && "bg-accent/60 [&_.text-subtle-foreground]:text-muted-foreground",
    current &&
      "bg-accent hover:bg-accent [&_.text-subtle-foreground]:text-muted-foreground [&>td:first-child]:shadow-active-bar",
    "transition-colors duration-(--motion-slow) ease-move",
    flash !== undefined && FLASH[flash],
  );
}

/** A click on a row works its primary control, unless it landed on a control of its own. */
function openPrimaryControl(event: MouseEvent<HTMLElement>) {
  // A click in a portalled menu bubbles here through React, though the menu is outside the row.
  const inside = event.target instanceof Node && event.currentTarget.contains(event.target);
  if (inside && !onControl(event)) {
    event.currentTarget.querySelector<HTMLElement>("[data-primary]")?.click();
  }
}

/**
 * A data row: its cells, a checkbox when selectable, its action on a control in its primary cell (a click elsewhere on
 * the row works it too), and on a phone its `aside` cells on a line under the primary cell's text.
 */
export function BodyRow<T extends RowData>({
  row,
  aside,
  primary,
  selectable,
  selectionDisabled = false,
  tapToSelect,
  options,
  selected,
  onSelect,
}: {
  readonly row: ListRow<T>;
  /** The columns whose cells a phone draws under the primary cell's text. */
  readonly aside: readonly string[];
  /** The column whose cell carries the row's control. */
  readonly primary: string | undefined;
  readonly selectable: boolean;
  readonly selectionDisabled?: boolean;
  /** A tap anywhere in the checkbox's cell ticks the row (a phone's finger misses a 16px box); never reaches the row's link. */
  readonly tapToSelect: boolean;
  readonly options: RowOptions<T>;
  readonly selected: boolean;
  /** Check or uncheck the row; `range` (a shift-click) sets every row on screen from the last one clicked to it. */
  readonly onSelect: (id: string, on: boolean, range: boolean) => void;
}) {
  const { hint: rowHint, name: rowName } = options;
  // Its page is open beside the table.
  const current = options.current === row.id;
  const link = options.link?.(row.original) ?? null;
  const flash = options.flash?.(row.original);
  const attention = options.attention?.(row.original);
  const quiet = (cell: Cell<Features, T, unknown>) => isQuiet(cell, primary);
  const second = secondLineCells(row, aside, primary);
  return (
    <AnimatedItem
      as="tr"
      className={rowClassName({ attention, current, flash, hasLink: link !== null, selected })}
      data-changed={flash}
      data-row={row.id}
      itemKey={row.id}
      onClick={link === null ? undefined : openPrimaryControl}
      // A row with no control still takes focus, so a click on it marks it (`focus:bg-muted/70`).
      tabIndex={link === null ? -1 : undefined}
    >
      {selectable ? (
        // biome-ignore lint/a11y/useKeyWithClickEvents: the checkbox in it is the keyboard's way; the cell only widens a finger's target.
        <td
          className="w-10 pl-4 max-sm:w-9 max-sm:pl-3"
          onClick={
            tapToSelect
              ? (event) => {
                  event.stopPropagation();
                  if (!selectionDisabled) onSelect(row.id, !selected, event.shiftKey);
                }
              : undefined
          }
        >
          <Checkbox
            aria-label={rowName === undefined ? "Select" : `Select ${rowName(row.original)}`}
            checked={selected}
            disabled={selectionDisabled}
            onClick={(event) => {
              event.stopPropagation();
              onSelect(row.id, !selected, event.shiftKey);
            }}
          />
        </td>
      ) : null}
      {row.getVisibleCells().map((cell) => (
        <td
          className={cn(
            "min-w-0 px-3 py-2 align-middle",
            // The box the row link's band stretches over.
            link !== null && cell.column.id === primary && "relative",
            cell.column.columnDef.meta?.className,
          )}
          key={cell.id}
        >
          {/* A grouped column's cell draws nothing (its group row says it); one that says more than the group's value keeps it. */}
          {quiet(cell) ? null : cell.column.id === primary ? (
            <PrimaryCell
              above={primaryPart(cell.column.columnDef.meta?.primaryAbove, row)}
              below={primaryPart(cell.column.columnDef.meta?.primaryBelow, row)}
            >
              {link === null ? (
                <CellContent cell={cell} />
              ) : (
                <PrimaryControl
                  current={current}
                  hint={rowHint?.(row.original) ?? null}
                  link={link}
                >
                  <CellContent cell={cell} />
                </PrimaryControl>
              )}
            </PrimaryCell>
          ) : link !== null &&
            cell.column.columnDef.meta?.rowLink === true &&
            !blank(cell.getValue()) ? (
            // The row's own link again, for the pointer: out of the tab order, the row keeps one control.
            <a
              className="block min-w-0 rounded-sm text-primary underline-offset-2 hover:underline"
              href={link.href}
              onClick={(event) => followInApp(event, link.follow)}
              tabIndex={-1}
            >
              <CellContent cell={cell} />
            </a>
          ) : (
            <CellContent cell={cell} />
          )}
          {cell.column.id === primary && second.length > 0 ? (
            <span
              className={cn(
                "mt-1 flex flex-wrap items-center gap-x-2 gap-y-1 text-xs text-muted-foreground",
                // Over the row link's band: its words let a tap through to the link, its own controls take theirs.
                link !== null &&
                  "pointer-events-none relative [&_:is(a,button,input,select,textarea,[role=button])]:pointer-events-auto",
              )}
            >
              {second.map(({ cell: c, drawn }) => (
                <span className="inline-flex min-w-0 items-center" key={c.id}>
                  {foldLabelOf(c.column, row.original) === undefined ? (
                    <span className="sr-only">{c.column.columnDef.meta?.label}: </span>
                  ) : (
                    <span className="mr-1 shrink-0 whitespace-nowrap">
                      {foldLabelOf(c.column, row.original)}{" "}
                    </span>
                  )}
                  {drawn}
                </span>
              ))}
            </span>
          ) : null}
        </td>
      ))}
    </AnimatedItem>
  );
}

/**
 * One cell as its column draws it. The renderer is called, never mounted (`flexRender` would mount it as a component):
 * a page builds its columns anew on every poll, so a mounted renderer is a new component type each time, and React
 * would remount the cell, closing any menu open in it.
 */
function drawCell<T extends RowData>(cell: Cell<Features, T, unknown>): ReactNode {
  const render = cell.column.columnDef.cell;
  if (typeof render === "function") {
    return render(cell.getContext());
  }
  return render ?? null;
}

function CellContent<T extends RowData>({ cell }: { readonly cell: Cell<Features, T, unknown> }) {
  return drawCell(cell);
}

/**
 * The primary cell's content: its link (or its bare content) with the column's own lines around it, `above` drawn first
 * though it follows the link in the DOM. Each line sits over the link's stretched band (`relative`), so its controls take
 * their own clicks; a click on its words bubbles to the row, which follows the link. Without either line, the link alone.
 */
function PrimaryCell({
  above,
  below,
  children,
}: {
  readonly above: ReactNode;
  readonly below: ReactNode;
  readonly children: ReactNode;
}) {
  if (above === null && below === null) {
    return children;
  }
  return (
    <span className="flex min-w-0 flex-col gap-1">
      {children}
      {above === null ? null : (
        <span className="relative order-first flex min-w-0 items-center">{above}</span>
      )}
      {below === null ? null : <span className="relative flex min-w-0 items-center">{below}</span>}
    </span>
  );
}
