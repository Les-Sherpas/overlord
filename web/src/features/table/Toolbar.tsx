"use no memo";

// TanStack Table keeps its state in a store and hands back the same table object every render: the React compiler
// would memoize what the builder methods (`getRowModel`, `getIsSorted`…) returned and draw a stale table.

import { useSettledAnnounce } from "@overlord/core/announce";
import { setColumnFilter } from "@overlord/core/table/filters";
import { sortChoice } from "@overlord/core/table/sortChoice";
import type { SortKey, View } from "@overlord/core/table/view";
import type { RowData } from "@tanstack/react-table";
import { cn } from "cn";
import { type ReactNode, type RefObject, useLayoutEffect, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { Count } from "@/components/ui/count";
import { useIsMobile } from "@/components/ui/use-mobile";
import { useAnnouncer } from "@/lib/announce";
import { BESIDE_SEARCH, COMPACT_ICON, type SecondaryTool } from "./compact";
import { type Facets, FilterChip } from "./filters";
import type { ListColumn, ListTable } from "./listTypes";
import { Search } from "./Search";
import { tableText } from "./table.i18n";
import {
  FilterMenu,
  hasPhoneItems,
  hasViewSections,
  type PhoneItems,
  type ToolbarFilters,
  ViewMenu,
  type ViewSections,
} from "./toolbarMenus";

/**
 * How wide a row of controls draws: its in-flow children (none hidden, none screen-reader-only) and the gaps between
 * them.
 */
function contentWidth(row: HTMLElement): number {
  const shown = Array.from(row.children).filter((child) => {
    const style = getComputedStyle(child);
    return style.display !== "none" && style.position !== "absolute";
  });
  const gap = Number.parseFloat(getComputedStyle(row).columnGap) || 0;
  return (
    shown.reduce((sum, child) => sum + child.getBoundingClientRect().width, 0) +
    gap * Math.max(0, shown.length - 1)
  );
}

/**
 * While `hold`, keeps the toolbar's `box` at least as wide as its controls (`bar`): a container sizes itself as if
 * empty, so the page header would see a toolbar of no width and let its icons spill over the title. Held, the header
 * gives the toolbar its room and lets the title give way, never the icons. jsdom has no ResizeObserver: nothing is
 * held there.
 */
function useHeldWidth(
  box: RefObject<HTMLDivElement | null>,
  bar: RefObject<HTMLDivElement | null>,
  hold: boolean,
) {
  // After every render: the bar's controls come and go with the page's filters and tools.
  useLayoutEffect(() => {
    const outer = box.current;
    const row = bar.current;
    if (outer === null || row === null) {
      return undefined;
    }
    if (!hold || typeof ResizeObserver === "undefined") {
      outer.style.minWidth = "";
      return undefined;
    }
    const holdWidth = () => {
      outer.style.minWidth = `${Math.ceil(contentWidth(row))}px`;
    };
    holdWidth();
    const observer = new ResizeObserver(holdWidth);
    for (const child of Array.from(row.children)) {
      observer.observe(child);
    }
    return () => observer.disconnect();
  });
}

/** The toolbar's count: `shown` of `total` rows named by `noun`, or the page's own words (`text`). */
type ToolbarCount = {
  readonly shown: number;
  readonly total: number;
  readonly noun: (count: number) => string;
  /** The count in the page's own words, in place of "`shown` of `total` rows". */
  readonly text?: string | undefined;
};

/** The toolbar's search box. */
type ToolbarSearch = {
  readonly label: string;
  /** The server answers the search: it is sent once typing rests. */
  readonly settle: boolean;
};

/** What View's Columns and Reset column widths act on. */
export type ToolbarColumns<T extends RowData> = {
  readonly hideable: readonly ListColumn<T>[];
  /** The columns empty in every row: offered unchecked and disabled. */
  readonly empty: readonly string[];
  /** The column whose cell names the row and carries its link. */
  readonly primary: string | undefined;
  /** The column widths the reader set (`held`), and putting every column back to its default; none on a phone. */
  readonly widths?: { readonly held: boolean; readonly reset: () => void } | undefined;
};

/** The page's tools beside the toolbar's own controls. */
type ToolbarTools = {
  /** The tools that step into the View menu on a phone. */
  readonly secondary: readonly SecondaryTool[];
  /**
   * A page action a phone reaches from the View menu's first row instead of a header button (`children`), which then
   * leaves the line: the Inbox's New todo, whose page still wants the primary tone but not an icon's width.
   */
  readonly phoneTool?: ReactNode;
  /** A phone's way to select every row on screen without the header row: an item in the View menu; none when it cannot. */
  readonly selectAll: { readonly count: number; readonly run: () => void } | undefined;
};

/** The count beside the filters, said aloud through a status of its own once it rests. */
function ToolbarCount({ count }: { readonly count: ToolbarCount }) {
  const { shown, total, noun, text } = count;
  const said =
    text ??
    (shown === total
      ? tableText("count", { noun: noun(total), total })
      : tableText("countOf", { noun: noun(total), shown, total }));
  const [status, announce] = useAnnouncer();
  useSettledAnnounce(said, announce);
  return (
    <>
      <span className="inline-flex h-header-control items-center whitespace-nowrap text-sm text-muted-foreground tabular-nums @max-3xl/toolbar:hidden">
        {text === undefined ? (
          // One flex item, so the spaces between the counts and the words stay.
          <span>
            {shown === total
              ? tableText.rich("count", { noun: noun(total), total: <Count value={total} /> })
              : tableText.rich("countOf", {
                  noun: noun(total),
                  shown: <Count value={shown} />,
                  total: <Count value={total} />,
                })}
          </span>
        ) : (
          text
        )}
      </span>
      <p aria-live="polite" className="sr-only" role="status">
        {status}
      </p>
    </>
  );
}

/**
 * Columns says what a reader can change: two columns or more besides the row's own (the primary, which names the
 * row), or one hidden to bring back. A lone column to hide is no choice worth a section on a phone's short sheet.
 */
function offersColumns<T extends RowData>({
  hideable,
  empty,
  primary,
}: ToolbarColumns<T>): boolean {
  return (
    hideable.filter((c) => c.id !== primary && !empty.includes(c.id)).length > 1 ||
    hideable.some((c) => !c.getIsVisible() && !empty.includes(c.id))
  );
}

/**
 * The bar above the table, drawn in the page header's one line: search, the active filters as chips, Filter (every
 * filterable column, the chosen values checked), the row count named, the page's tools, and View: Sort (the page's own
 * order first, then each column on screen up and down, on every screen, the one sort a phone has with no header row),
 * Group by and the columns menu, once it holds a choice, which offers a column empty in every row (`empty`) unchecked
 * and disabled, saying so.
 * Compact, the chips and the count step out and Filter and View become icons, Filter badged with how many filters hold.
 * The count is said aloud through a status of its own once it rests, never on every keystroke or poll.
 */
export function Toolbar<T extends RowData>({
  table,
  view,
  onView,
  groups,
  search,
  count,
  served,
  filterInView,
  sort,
  columns,
  tools,
  children,
}: {
  readonly table: ListTable<T>;
  readonly view: View;
  readonly onView: (view: View) => void;
  readonly groups: readonly { readonly id: string; readonly label: string }[];
  readonly search: ToolbarSearch;
  readonly count: ToolbarCount;
  readonly served?: Facets | undefined;
  /** A phone's Filter is a submenu of View, the header line having room for one icon fewer. */
  readonly filterInView: boolean;
  /** The columns the View menu's Sort offers, in their order, and the page's own order: what Sort's Default sets. */
  readonly sort: {
    readonly columns: readonly ListColumn<T>[];
    readonly defaults: readonly SortKey[];
  };
  readonly columns: ToolbarColumns<T>;
  readonly tools: ToolbarTools;
  readonly children?: ReactNode;
}) {
  const setFilter = (id: string, values: string[]) => onView(setColumnFilter(view, id, values));
  const filterable = table.getAllLeafColumns().filter((c) => c.columnDef.meta?.filter);
  const active = filterable.filter((c) => (view.filters[c.id] ?? []).length > 0);
  const filters: ToolbarFilters<T> = { active, filterable, served, setFilter };
  const [searching, setSearching] = useState(false);
  const phone = useIsMobile();
  // `filterInView`: a phone's header line is short, so the Filter button steps into View, one row down.
  const menuFilter = phone && filterInView && filterable.length > 0;
  const sortValue = sortChoice(
    view.sort,
    sort.columns.map((c) => c.id),
    sort.defaults,
  );
  const sortedBy = sort.columns.find((c) => sortValue.startsWith(`${c.id}:`));
  const viewHolds = sortedBy !== undefined || (menuFilter && active.length > 0);
  const held = [
    sortedBy === undefined
      ? null
      : tableText("heldSorted", { label: sortedBy.columnDef.meta?.label ?? "" }),
    menuFilter && active.length > 0 ? tableText("heldFiltered", { n: active.length }) : null,
  ].filter((part) => part !== null);
  // A search that holds keeps the field open: a filtered list never hides why it is short.
  const open = searching || view.q !== "";
  const box = useRef<HTMLDivElement>(null);
  const bar = useRef<HTMLDivElement>(null);

  // An open search takes the whole line, so nothing is held for it.
  useHeldWidth(box, bar, phone && !open);
  const barTools = phone ? [] : tools.secondary;
  // A page action given for a phone (`phoneTool`) takes the View menu's first row there, and the page's own tools
  // leave the header line, which the title then keeps to itself.
  const inView = phone && tools.phoneTool !== undefined;
  // Held while the menu is open, so a tick never takes the section away under the finger.
  const columnsNow = offersColumns(columns);
  const [columnsHeld, setColumnsHeld] = useState<boolean | null>(null);
  const sections: ViewSections<T> = {
    columns: (columnsHeld ?? columnsNow) ? columns.hideable : [],
    defaultSort: sort.defaults,
    empty: columns.empty,
    groups,
    sortable: sort.columns,
    sortValue,
    widths: columns.widths,
  };
  const phoneItems: PhoneItems<T> = {
    filters: menuFilter ? filters : null,
    menuTools: phone ? tools.secondary : [],
    phoneTool: tools.phoneTool,
    selectAll: tools.selectAll,
  };
  return (
    <div className="@container/toolbar w-full min-w-0" ref={box}>
      <div
        className="group/bar flex items-center gap-0.5 @max-3xl/toolbar:justify-end @3xl/toolbar:gap-2"
        data-search={open ? "open" : "closed"}
        ref={bar}
      >
        <Search
          label={search.label}
          settle={search.settle}
          onChange={(q) => onView({ ...view, q })}
          onOpen={setSearching}
          value={view.q}
        />
        {active.map((c) => (
          <FilterChip
            chosen={view.filters[c.id] ?? []}
            column={c}
            key={c.id}
            setFilter={setFilter}
          />
        ))}
        {filterable.length === 0 || menuFilter ? null : (
          <FilterMenu filters={filters} onView={onView} view={view} />
        )}
        <ToolbarCount count={count} />
        <div
          className={cn(
            "ml-auto flex shrink-0 items-center gap-0.5 @3xl/toolbar:gap-2",
            BESIDE_SEARCH,
          )}
        >
          {barTools.map((t) => (
            <Button
              className={COMPACT_ICON}
              key={t.id}
              onClick={t.onSelect}
              size="header"
              title={t.label}
              variant="outline"
            >
              <span aria-hidden="true" className="inline-flex @3xl/toolbar:hidden">
                {t.icon}
              </span>
              <span className="@max-3xl/toolbar:sr-only">{t.label}</span>
            </Button>
          ))}
          {inView ? null : children}
          {hasViewSections(sections) || hasPhoneItems(phoneItems) ? (
            <ViewMenu
              holds={viewHolds}
              label={
                held.length === 0 ? undefined : tableText("viewHeld", { held: held.join(", ") })
              }
              onOpenChange={(on) => setColumnsHeld(on ? columnsNow : null)}
              onView={onView}
              phone={phoneItems}
              sections={sections}
              view={view}
            />
          ) : null}
        </div>
      </div>
    </div>
  );
}
