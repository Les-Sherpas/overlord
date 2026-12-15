"use no memo";
import { valueCounts } from "@overlord/core/table/filters";
import type { View } from "@overlord/core/table/view";
import type { RowData } from "@tanstack/react-table";
import { ChevronDownIcon, XIcon } from "lucide-react";
import { Fragment, type ReactNode } from "react";
import {
  DropdownMenu,
  DropdownMenuCheckboxItem,
  DropdownMenuContent,
  DropdownMenuGroup,
  DropdownMenuLabel,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import type { ListColumn, ListTable } from "./listTypes";

/** A value as a column's menus and chips name it. */
export function valueText<T extends RowData>(column: ListColumn<T>, value: string): ReactNode {
  return column.columnDef.meta?.valueLabel?.(value) ?? (value === "" ? "none" : value);
}

/** A filter menu's counts, by column id: a server-driven list's own answer, in place of counting the loaded rows. */
export type Facets = Readonly<Record<string, readonly (readonly [string, number])[]>>;

/** The distinct values of a filterable column across the rows the other filters leave, most frequent first. */
export function facets<T extends RowData>(
  column: ListColumn<T>,
  from?: Facets,
): readonly (readonly [string, number])[] {
  const served = from?.[column.id];
  if (served !== undefined) {
    return served;
  }
  return valueCounts(column.getFacetedUniqueValues());
}

/** The checkboxes of one column's filter: its distinct values with their counts, the chosen ones checked. */
export function FilterItems<T extends RowData>({
  column,
  chosen,
  onChoose,
  served,
}: {
  readonly column: ListColumn<T>;
  readonly chosen: readonly string[];
  readonly onChoose: (values: string[]) => void;
  readonly served?: Facets | undefined;
}) {
  return (
    <DropdownMenuGroup>
      <DropdownMenuLabel>{column.columnDef.meta?.label}</DropdownMenuLabel>
      {facets(column, served).map(([value, n]) => (
        <DropdownMenuCheckboxItem
          checked={chosen.includes(value)}
          closeOnClick={false}
          key={value}
          onCheckedChange={(on) =>
            onChoose(on ? [...chosen, value] : chosen.filter((v) => v !== value))
          }
        >
          <span className="min-w-0 flex-1 truncate max-md:whitespace-normal">
            {valueText(column, value)}
          </span>
          <span className="pl-3 text-xs text-muted-foreground tabular-nums">{n}</span>
        </DropdownMenuCheckboxItem>
      ))}
    </DropdownMenuGroup>
  );
}

/** An active filter as a chip: the column, its values, a menu to change them and a button to drop it. */
export function FilterChip<T extends RowData>({
  column,
  chosen,
  setFilter,
}: {
  readonly column: ListColumn<T>;
  readonly chosen: readonly string[];
  readonly setFilter: (id: string, values: string[]) => void;
}) {
  const label = column.columnDef.meta?.label ?? column.id;
  return (
    <span className="inline-flex h-header-control min-w-0 shrink items-center rounded-lg border border-accent-border bg-accent text-sm text-accent-foreground @max-3xl/toolbar:hidden">
      <DropdownMenu>
        <DropdownMenuTrigger
          render={
            <button
              className="inline-flex h-full min-w-0 items-center gap-1.5 rounded-l-lg pl-2.5 pr-1.5 focus-visible:ring-3 focus-visible:ring-ring/50 focus-visible:outline-none"
              type="button"
            >
              <span className="text-muted-foreground">{label}:</span>
              <span className="min-w-0 max-w-56 truncate font-medium">
                {chosen.slice(0, 2).map((v, i) => (
                  <Fragment key={v}>
                    {i === 0 ? "" : ", "}
                    {valueText(column, v)}
                  </Fragment>
                ))}
                {chosen.length > 2 ? ` +${chosen.length - 2}` : ""}
              </span>
              <ChevronDownIcon aria-hidden="true" className="size-3.5" />
            </button>
          }
        />
        <DropdownMenuContent align="start" className="max-h-80 min-w-52">
          <FilterItems
            chosen={chosen}
            column={column}
            onChoose={(values) => setFilter(column.id, values)}
          />
        </DropdownMenuContent>
      </DropdownMenu>
      <button
        aria-label={`Remove the ${label} filter`}
        className="inline-flex h-full items-center rounded-r-lg pr-2 pl-1 hover:text-foreground focus-visible:ring-3 focus-visible:ring-ring/50 focus-visible:outline-none"
        onClick={() => setFilter(column.id, [])}
        type="button"
      >
        <XIcon aria-hidden="true" className="size-3.5" />
      </button>
    </span>
  );
}

/** The filters a view holds on the table's filterable columns, each column with the values it keeps. */
export function heldFilters<T extends RowData>(
  table: ListTable<T>,
  view: View,
): readonly { readonly column: ListColumn<T>; readonly values: readonly string[] }[] {
  return table
    .getAllLeafColumns()
    .filter((c) => c.columnDef.meta?.filter === true && (view.filters[c.id] ?? []).length > 0)
    .map((column) => ({ column, values: view.filters[column.id] ?? [] }));
}

/**
 * A phone's word on why a filtered list is short, over its rows, where the Filter button and its chips have stepped
 * into View: the values that hold and the count, with a button that clears them in one tap.
 */
export function FilteredLine<T extends RowData>({
  held,
  count,
  onClear,
}: {
  readonly held: readonly { readonly column: ListColumn<T>; readonly values: readonly string[] }[];
  readonly count: string;
  readonly onClear: () => void;
}) {
  const values = held.flatMap(({ column, values: kept }) =>
    kept.map((v) => ({ key: `${column.id}:${v}`, text: valueText(column, v) })),
  );
  return (
    // 32px tall, 8px over the rows: the clear button's 44px target reaches into the gaps either side.
    <div className="-mb-2 flex h-8 min-w-0 items-center gap-1 text-sm text-muted-foreground">
      <p className="flex min-w-0 flex-1 items-center gap-1">
        <span className="min-w-0 truncate">
          Filtered:{" "}
          {values.map((v, i) => (
            <Fragment key={v.key}>
              {i === 0 ? "" : ", "}
              {v.text}
            </Fragment>
          ))}
        </span>
        <span className="shrink-0 whitespace-nowrap tabular-nums">· {count}</span>
      </p>
      <button
        aria-label="Clear filters"
        className="relative inline-flex size-8 shrink-0 items-center justify-center rounded-md hover:text-foreground focus-visible:ring-3 focus-visible:ring-ring/50 focus-visible:outline-none after:absolute after:-inset-1.5"
        onClick={onClear}
        type="button"
      >
        <XIcon aria-hidden="true" className="size-4" />
      </button>
    </div>
  );
}
