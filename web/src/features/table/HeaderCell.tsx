"use no memo";

// TanStack Table keeps its state in a store and hands back the same table object every render: the React compiler
// would memoize what the builder methods (`getRowModel`, `getIsSorted`…) returned and draw a stale table.

import type { View } from "@overlord/core/table/view";
import type { Header, RowData } from "@tanstack/react-table";
import { cn } from "cn";
import { ArrowDownIcon, ArrowUpDownIcon, ArrowUpIcon, FilterIcon } from "lucide-react";
import { Button } from "@/components/atoms/Button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuTrigger,
} from "@/components/atoms/DropdownMenu";
import { Tip } from "@/components/atoms/Tooltip";
import { heightVar } from "@/lib/heightVar";
import type { Features } from "./features";
import { type Facets, FilterItems } from "./filters";
import { ResizeHandle, type ResizeProps } from "./ResizeHandle";

function SortMark({ dir }: { readonly dir: false | "asc" | "desc" }) {
  if (dir === "asc") {
    return <ArrowUpIcon aria-hidden="true" className="size-3.5 text-foreground" />;
  }
  if (dir === "desc") {
    return <ArrowDownIcon aria-hidden="true" className="size-3.5 text-foreground" />;
  }
  return (
    <ArrowUpDownIcon
      aria-hidden="true"
      className="size-3.5 opacity-0 group-hover/th:opacity-60 group-focus-within/th:opacity-60"
    />
  );
}

function ariaSort(dir: false | "asc" | "desc"): "ascending" | "descending" | "none" {
  if (dir === "asc") {
    return "ascending";
  }
  return dir === "desc" ? "descending" : "none";
}

/**
 * A column header cell: sticks under the page's header bar while the list scrolls under it (the bar sits 1rem, the
 * page scroller's padding, above where sticky offsets count from). A sticky cell leaves the table's collapsed borders
 * behind: its bottom rule is a shadow it carries.
 */
export const STUCK_HEAD =
  "sticky top-[calc(var(--page-header,1rem)-1rem)] z-[2] bg-card shadow-[inset_0_-1px_0_var(--color-border)]";

/** Keeps `--table-head` on the table at the column header's height: a group row sticks under it. */
export const measureHead = heightVar("--table-head");

/**
 * A header: the label as a button that cycles its sort, and its filter's funnel when the column has one. On a touch
 * screen the funnel is gone (the toolbar's + Filter and chips hold the same filters, at a size a finger hits, where a
 * funnel beside a narrow column's label ran into the next one) and the sort button grows to a finger's height. `bare`
 * (a phone, where the header row is said to screen readers only) draws the label alone: no control hides there, the
 * View menu's Sort sorts instead.
 */
export function HeaderCell<T extends RowData>({
  header,
  view,
  setFilter,
  served,
  resize,
  bare,
}: {
  readonly header: Header<Features, T, unknown>;
  readonly view: View;
  readonly setFilter: (id: string, values: string[]) => void;
  readonly served?: Facets | undefined;
  /** Its width's handle, on the edge that moves as it resizes; none for a column that keeps its width. */
  readonly resize?: ResizeProps | undefined;
  readonly bare: boolean;
}) {
  const column = header.column;
  const meta = column.columnDef.meta;
  const dir = column.getIsSorted();
  const chosen = view.filters[column.id] ?? [];
  if (bare) {
    return (
      <th
        aria-sort={column.getCanSort() ? ariaSort(dir) : undefined}
        className={meta?.className}
        scope="col"
      >
        {meta?.label}
      </th>
    );
  }
  return (
    <th
      aria-sort={column.getCanSort() ? ariaSort(dir) : undefined}
      className={cn(
        "group/th h-8 px-3 text-left text-2xs font-medium tracking-caps whitespace-nowrap text-subtle-foreground uppercase",
        STUCK_HEAD,
        meta?.className,
      )}
      scope="col"
    >
      <span className="inline-flex items-center gap-0.5">
        {column.getCanSort() ? (
          <Tip text="Sort; shift-click adds a key">
            <button
              className="-ml-1 inline-flex items-center gap-1 rounded-sm px-1 py-0.5 hover:text-foreground focus-visible:ring-3 focus-visible:ring-ring/50 focus-visible:outline-none pointer-coarse:min-h-11"
              onClick={column.getToggleSortingHandler()}
              type="button"
            >
              {meta?.label}
              <SortMark dir={dir} />
            </button>
          </Tip>
        ) : (
          <span className={meta?.quiet ? "sr-only" : undefined}>{meta?.label}</span>
        )}
        {meta?.filter ? (
          <DropdownMenu>
            <DropdownMenuTrigger
              render={
                <Button
                  aria-label={`Filter ${meta.label}`}
                  className={cn(
                    "size-6 rounded-sm pointer-coarse:hidden",
                    chosen.length === 0 &&
                      "opacity-0 group-hover/th:opacity-100 group-focus-within/th:opacity-100",
                  )}
                  size="icon-xs"
                  variant="ghost"
                >
                  <FilterIcon className={chosen.length > 0 ? "fill-current text-primary" : ""} />
                </Button>
              }
            />
            <DropdownMenuContent align="start" className="max-h-80 min-w-52">
              <FilterItems
                chosen={chosen}
                column={column}
                onChoose={(values) => setFilter(column.id, values)}
                served={served}
              />
            </DropdownMenuContent>
          </DropdownMenu>
        ) : null}
      </span>
      {resize === undefined ? null : <ResizeHandle label={meta?.label ?? column.id} {...resize} />}
    </th>
  );
}
