"use no memo";

// TanStack Table keeps its state in a store and hands back the same table object every render: the React compiler
// would memoize what the builder methods (`getRowModel`, `getIsSorted`…) returned and draw a stale table.

import { SETTLE_MS, useSettledAnnounce } from "@overlord/core/announce";
import { blank } from "@overlord/core/table/columnVisibility";
import {
  flattenRows,
  hiddenBy,
  pageFilters,
  setColumnFilter,
  valueCounts,
} from "@overlord/core/table/filters";
import { searchPlaceholder, useSettledText } from "@overlord/core/table/searchBox";
import { useRowSelection } from "@overlord/core/table/selection";
import { clampSize, fitSizes, layoutColumns } from "@overlord/core/table/sizing";
import { DEFAULT_SORT, sortChoice, sortOfChoice } from "@overlord/core/table/sortChoice";
import type { SortKey, View } from "@overlord/core/table/view";
import { viewTableOptions } from "@overlord/core/table/viewOptions";
import {
  MOTION_DURATION_S,
  MOTION_EASE,
  MOTION_EASE_MOVE,
  MOTION_FAST_S,
} from "@overlord/core/tokens/motion";
import {
  type Cell,
  type Column,
  functionalUpdate,
  type Header,
  type Row,
  type RowData,
  type Table,
  useTable,
} from "@tanstack/react-table";
import { cn } from "cn";
import {
  ArrowDownIcon,
  ArrowUpDownIcon,
  ArrowUpIcon,
  ChevronDownIcon,
  ChevronRightIcon,
  FilterIcon,
  FilterXIcon,
  ListChecksIcon,
  ListFilterIcon,
  PlusIcon,
  RotateCcwIcon,
  SearchIcon,
  SlidersHorizontalIcon,
  XIcon,
} from "lucide-react";
import { AnimatePresence, m } from "motion/react";
import {
  Fragment,
  type MouseEvent,
  type ReactNode,
  type RefObject,
  useId,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { flushSync } from "react-dom";
import { useHotkeys } from "react-hotkeys-hook";
import {
  AnimatedItem,
  AnimatedList,
  type ListMotion,
  NO_MOTION,
} from "@/components/ui/animated-list";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { Count } from "@/components/ui/count";
import {
  DropdownMenu,
  DropdownMenuCheckboxItem,
  DropdownMenuContent,
  DropdownMenuGroup,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSeparator,
  DropdownMenuSub,
  DropdownMenuSubContent,
  DropdownMenuSubTrigger,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { Input } from "@/components/ui/input";
import { useIsMobile } from "@/components/ui/use-mobile";
import { useAnnouncer } from "@/lib/announce";
import { heightVar } from "@/lib/heightVar";
import { pageOwns, usePageKeys, useSingleKeys } from "@/lib/keys";
import { followInApp, type InAppLink } from "@/lib/links";
import { useMediaQuery } from "@/lib/media";
import { useStoredList, useStoredSizes } from "@/lib/storage";
import { type Col, type Features, features } from "./features";
import { useColumnVisibility } from "./state";
import { TableEmpty, type TableEmptyContent } from "./TableEmpty";

type ListTable<T extends RowData> = Table<Features, T>;
type ListColumn<T extends RowData> = Column<Features, T, unknown>;
type ListRow<T extends RowData> = Row<Features, T>;

/** A value as a column's menus and chips name it. */
function valueText<T extends RowData>(column: ListColumn<T>, value: string): ReactNode {
  return column.columnDef.meta?.valueLabel?.(value) ?? (value === "" ? "none" : value);
}

/** A filter menu's counts, by column id: a server-driven list's own answer, in place of counting the loaded rows. */
type Facets = Readonly<Record<string, readonly (readonly [string, number])[]>>;

/** The distinct values of a filterable column across the rows the other filters leave, most frequent first. */
function facets<T extends RowData>(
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
function FilterItems<T extends RowData>({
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
const STUCK_HEAD =
  "sticky top-[calc(var(--page-header,1rem)-1rem)] z-[2] bg-card shadow-[inset_0_-1px_0_var(--color-border)]";

/** Keeps `--table-head` on the table at the column header's height: a group row sticks under it. */
const measureHead = heightVar("--table-head");

/**
 * A header: the label as a button that cycles its sort, and its filter's funnel when the column has one. On a touch
 * screen the funnel is gone (the toolbar's + Filter and chips hold the same filters, at a size a finger hits, where a
 * funnel beside a narrow column's label ran into the next one) and the sort button grows to a finger's height. `bare`
 * (a phone, where the header row is said to screen readers only) draws the label alone: no control hides there, the
 * View menu's Sort sorts instead.
 */
function HeaderCell<T extends RowData>({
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
        "group/th h-8 px-3 text-left text-2xs font-medium tracking-[0.08em] whitespace-nowrap text-subtle-foreground uppercase",
        STUCK_HEAD,
        meta?.className,
      )}
      scope="col"
    >
      <span className="inline-flex items-center gap-0.5">
        {column.getCanSort() ? (
          <button
            className="-ml-1 inline-flex items-center gap-1 rounded-sm px-1 py-0.5 hover:text-foreground focus-visible:ring-3 focus-visible:ring-ring/50 focus-visible:outline-none pointer-coarse:min-h-11"
            onClick={column.getToggleSortingHandler()}
            title="Sort; shift-click adds a key"
            type="button"
          >
            {meta?.label}
            <SortMark dir={dir} />
          </button>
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

type ResizeProps = {
  /**
   * The edge it sits on: `end` when a flexible column lies after it (that edge follows the pointer as the flexible
   * one gives way), else `start`, which a drag to the left widens.
   */
  readonly edge: "start" | "end";
  /** Its width as drawn, px. */
  readonly width: number;
  readonly min: number;
  readonly max: number;
  /** Resize it to this many px (the table keeps it within its bounds and the room). */
  readonly onWidth: (px: number) => void;
  /** A drag starts (true) or ends (false): its widths are kept once it ends, not on every move. */
  readonly onDrag: (on: boolean) => void;
  /** Back to its default width. */
  readonly onReset: () => void;
};

/** How far one arrow key moves a column's edge, px; Shift moves it four times as far. */
const RESIZE_STEP = 8;

/**
 * A ref that reports its element's inner width as it changes. jsdom has no ResizeObserver: there nothing is reported,
 * and the columns are drawn at their widths as held.
 */
function widthRef(set: (px: number) => void): (el: HTMLElement | null) => (() => void) | undefined {
  return (el) => {
    if (el === null || typeof ResizeObserver === "undefined") {
      return undefined;
    }
    const observer = new ResizeObserver(() => set(el.clientWidth));
    observer.observe(el);
    return () => observer.disconnect();
  };
}

/**
 * A ref that reports its element's outer height as it changes, and 0 once the element is gone. jsdom has no
 * ResizeObserver: there nothing is reported, the height stays 0.
 */
function heightRef(
  set: (px: number) => void,
): (el: HTMLElement | null) => (() => void) | undefined {
  return (el) => {
    if (el === null || typeof ResizeObserver === "undefined") {
      return undefined;
    }
    const observer = new ResizeObserver(() => set(el.getBoundingClientRect().height));
    observer.observe(el);
    return () => {
      observer.disconnect();
      set(0);
    };
  };
}

/**
 * A column's resize handle: a strip along its header's edge that a mouse, a finger or a pen drags (the edge follows the
 * pointer), a double-click puts back to its default width, and the keyboard reaches as a separator whose value is the
 * width: Right and Up widen, Left and Down narrow, Home and End go to its bounds. Its line shows while the header row
 * is hovered, and stays lit while it is dragged or focused.
 */
function ResizeHandle({
  label,
  edge,
  width,
  min,
  max,
  onWidth,
  onDrag,
  onReset,
}: ResizeProps & {
  readonly label: string;
}) {
  const from = useRef<{ readonly x: number; readonly width: number } | null>(null);
  const [dragging, setDragging] = useState(false);
  const sign = edge === "end" ? 1 : -1;
  const stop = () => {
    if (from.current !== null) {
      from.current = null;
      setDragging(false);
      onDrag(false);
    }
  };
  return (
    // biome-ignore lint/a11y/useSemanticElements: an `hr` takes no focus nor keys; a focusable separator is the ARIA window splitter.
    <div
      aria-label={`Resize ${label}`}
      aria-orientation="vertical"
      aria-valuemax={max}
      aria-valuemin={min}
      aria-valuenow={width}
      className={cn(
        "absolute inset-y-0 z-[1] w-2 cursor-col-resize touch-none outline-none select-none pointer-coarse:w-5",
        "after:absolute after:inset-y-1.5 after:w-0.5 after:rounded-full after:transition-colors",
        "group-hover/head:after:bg-border hover:after:bg-ring focus-visible:after:bg-ring data-dragging:after:bg-ring",
        edge === "end" ? "right-0 after:right-0" : "left-0 after:left-0",
      )}
      data-dragging={dragging ? "" : undefined}
      onDoubleClick={onReset}
      onKeyDown={(event) => {
        const step = event.shiftKey ? RESIZE_STEP * 4 : RESIZE_STEP;
        const to = {
          ArrowDown: width - step,
          ArrowLeft: width - step,
          ArrowRight: width + step,
          ArrowUp: width + step,
          End: max,
          Home: min,
        }[event.key];
        if (to !== undefined) {
          event.preventDefault();
          onWidth(to);
        }
      }}
      onLostPointerCapture={stop}
      onPointerDown={(event) => {
        if (event.button !== 0) {
          return;
        }
        // No text selection, no scroll: the pointer is the edge's until it lets go.
        event.preventDefault();
        event.currentTarget.setPointerCapture(event.pointerId);
        from.current = { width, x: event.clientX };
        setDragging(true);
        onDrag(true);
      }}
      onPointerMove={(event) => {
        const start = from.current;
        if (start !== null && event.clientX !== start.x) {
          onWidth(start.width + sign * (event.clientX - start.x));
        }
      }}
      onPointerUp={stop}
      role="separator"
      tabIndex={0}
      title="Drag to resize; double-click for its default width"
    />
  );
}

/** An active filter as a chip: the column, its values, a menu to change them and a button to drop it. */
function FilterChip<T extends RowData>({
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
function heldFilters<T extends RowData>(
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
function FilteredLine<T extends RowData>({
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

/**
 * The toolbar's two widths, read off its own container: from `@3xl` (768px of toolbar) every control is drawn in
 * full; under it every control is a borderless icon, each a 44px target on touch, and search is one of them until it
 * opens. On touch a folded icon is drawn 36px wide and its target widened to 44px by an invisible band of 4px each
 * side; a margin of 3px each side, with the bar's 2px gap, keeps two neighbours 44px apart, so neither band covers the
 * other's, and the icons and a page title still fit a 320px phone. The band starts inside the button's 1px transparent
 * border, so it reaches 5px past the padding edge. A page's own tools use it too, so they fold the same way.
 */
export const COMPACT_ICON =
  "relative @max-3xl/toolbar:size-header-control @max-3xl/toolbar:gap-0 @max-3xl/toolbar:px-0 @max-3xl/toolbar:border-transparent @max-3xl/toolbar:bg-transparent @max-3xl/toolbar:shadow-none pointer-coarse:@max-3xl/toolbar:mx-[3px] pointer-coarse:@max-3xl/toolbar:w-9 pointer-coarse:@max-3xl/toolbar:after:absolute pointer-coarse:@max-3xl/toolbar:after:-inset-x-[5px] pointer-coarse:@max-3xl/toolbar:after:inset-y-0";

/**
 * A page tool that can step aside: drawn as a header button (the label from `@3xl`, an icon under it) where the toolbar
 * has room, and, on a phone, an item at the top of the View menu, so the icons the title shares the header line with
 * stay few. Give the ones a phone owner needs less often (Mark seen) as `secondaryTools`; the page's one primary
 * action stays in `tools`.
 */
export type SecondaryTool = {
  readonly id: string;
  readonly label: string;
  /** Its icon, drawn beside the label in the menu and alone on a compact bar. */
  readonly icon: ReactNode;
  readonly onSelect: () => void;
};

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

/** The word a column's `aside` cell carries before it on a phone's second line, for its `row` (`foldLabel`). */
function foldLabelOf<T extends RowData>(column: ListColumn<T>, row: T): string | undefined {
  const label = column.columnDef.meta?.foldLabel;
  // `Col<T>` types a label's row as the table's own, which `row` is.
  const word = typeof label === "function" ? (label as (row: T) => string)(row) : label;
  // A label that comes out empty says nothing: the column is named to a screen reader only, as with none.
  return word === "" ? undefined : word;
}

/** Hidden on a compact toolbar while its search is open: the field takes the whole row. */
const BESIDE_SEARCH = "@max-3xl/toolbar:group-data-[search=open]/bar:hidden";

/**
 * The search box: `/` focuses it from anywhere on the page; Escape clears it, and on an empty box leaves it. On a touch
 * screen the label drops its leading `/`, a key there is no keyboard to press. Compact, it is a magnifier button until
 * opened; open, it takes the whole row, and on a phone the page title steps aside for it, until it is closed
 * or left empty. Folded, the field is not drawn at all, so neither Tab nor a screen reader lands on a field no one can
 * see: the magnifier is the way in for the keyboard as for the finger, and `/` opens the bar before it focuses the field.
 */
function Search({
  value,
  label,
  settle,
  onOpen,
  onChange,
}: {
  readonly value: string;
  readonly label: string;
  /** A search the server answers: the typed text reaches `onChange` once typing rests, not on every key. */
  readonly settle: boolean;
  readonly onOpen: (open: boolean) => void;
  readonly onChange: (q: string) => void;
}) {
  const [typed, type, clear] = useSettledText(value, settle ? SETTLE_MS : 0, onChange);
  const box = useRef<HTMLInputElement>(null);
  const magnifier = useRef<HTMLButtonElement>(null);
  // The bar opens before the field takes the focus: folded, the field is not drawn, and a phone raises its keyboard
  // only for a focus given in the tap itself.
  const openAndFocus = () => {
    flushSync(() => onOpen(true));
    box.current?.focus();
  };
  // `/` focuses the search from anywhere on the page, under `pageKey`'s rules.
  usePageKeys("/", (event) => {
    event.preventDefault();
    openAndFocus();
  });
  const coarse = useMediaQuery("(pointer: coarse)");
  // The `/` hint only while `/` works, which the owner may have turned off; a phone's placeholder has no use for it.
  const slash = useSingleKeys();
  return (
    <>
      {/* Drawn only on a compact bar while the search is folded: the way in there, for the pointer and the keyboard. */}
      <Button
        aria-label="Search"
        className={cn("@3xl/toolbar:hidden group-data-[search=open]/bar:hidden", COMPACT_ICON)}
        onClick={openAndFocus}
        ref={magnifier}
        size="icon-header"
        variant="ghost"
      >
        <SearchIcon />
      </Button>
      <div
        className="relative flex min-w-0 flex-1 items-center @3xl/toolbar:w-64 @3xl/toolbar:min-w-32 @3xl/toolbar:shrink @max-3xl/toolbar:group-data-[search=closed]/bar:hidden"
        data-slot="list-search"
      >
        <SearchIcon
          aria-hidden="true"
          className="pointer-events-none absolute left-2.5 size-4 text-subtle-foreground"
        />
        <Input
          aria-keyshortcuts={slash ? "/" : undefined}
          aria-label="Search"
          className="pl-8"
          onBlur={() => {
            if (typed === "") {
              onOpen(false);
            }
          }}
          onChange={(e) => type(e.target.value)}
          onFocus={() => onOpen(true)}
          onKeyDown={(e) => {
            if (e.key !== "Escape") {
              return;
            }
            if (typed !== "") {
              clear();
              return;
            }
            // Leaving an empty box folds a compact bar: the focus goes back to the magnifier that stands for it, where
            // one is drawn, so the keyboard keeps its place.
            const field = e.currentTarget;
            flushSync(() => onOpen(false));
            magnifier.current?.focus();
            if (document.activeElement === field) {
              field.blur();
            }
          }}
          placeholder={searchPlaceholder(label, slash, coarse)}
          ref={box}
          size="header"
          value={typed}
        />
      </div>
      <Button
        aria-label="Close search"
        className={cn(
          "hidden @max-3xl/toolbar:group-data-[search=open]/bar:inline-flex",
          COMPACT_ICON,
        )}
        onClick={() => {
          clear();
          onOpen(false);
          box.current?.blur();
        }}
        // The field keeps the focus until the click lands, so its blur does not fold the bar under the pointer; the
        // click then lets go of it, so no keystroke goes to a folded field. The keyboard closes with Escape, and Tab
        // leaves the field for the next control, never for this button, which folds away with the bar.
        onPointerDown={(e) => e.preventDefault()}
        tabIndex={-1}
        size="icon-header"
        variant="ghost"
      >
        <XIcon />
      </Button>
    </>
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
function Toolbar<T extends RowData>({
  table,
  view,
  onView,
  groups,
  searchLabel,
  hideable,
  empty,
  shown,
  total,
  noun,
  served,
  settle,
  countText,
  children,
  widths,
  sortable,
  defaultSort,
  secondary,
  selectAll,
  filterInView,
  primary,
  phoneTool,
}: {
  readonly table: ListTable<T>;
  readonly view: View;
  readonly onView: (view: View) => void;
  readonly groups: readonly { readonly id: string; readonly label: string }[];
  readonly searchLabel: string;
  readonly hideable: readonly ListColumn<T>[];
  readonly empty: readonly string[];
  readonly shown: number;
  readonly total: number;
  readonly noun: (count: number) => string;
  readonly served?: Facets | undefined;
  /** The server answers the search: it is sent once typing rests. */
  readonly settle: boolean;
  /** The count in the page's own words, in place of "`shown` of `total` rows". */
  readonly countText?: string;
  readonly children?: ReactNode;
  /** The column widths the reader set (`held`), and putting every column back to its default; none on a phone. */
  readonly widths?: { readonly held: boolean; readonly reset: () => void } | undefined;
  /** The columns the View menu's Sort offers, in their order. */
  readonly sortable: readonly ListColumn<T>[];
  /** The page's own order: what Sort's Default sets. */
  readonly defaultSort: readonly SortKey[];
  /** The tools that step into the View menu on a phone. */
  readonly secondary: readonly SecondaryTool[];
  /** A phone's way to select every row on screen without the header row: an item in the View menu; none when it cannot. */
  readonly selectAll: { readonly count: number; readonly run: () => void } | undefined;
  /** A phone's Filter is a submenu of View, the header line having room for one icon fewer. */
  readonly filterInView: boolean;
  /** The column whose cell names the row and carries its link. */
  readonly primary: string | undefined;
  /**
   * A page action a phone reaches from the View menu's first row instead of a header button (`tools`), which then
   * leaves the line: the Inbox's New todo, whose page still wants the primary tone but not an icon's width.
   */
  readonly phoneTool?: ReactNode;
}) {
  const setFilter = (id: string, values: string[]) => onView(setColumnFilter(view, id, values));
  const filterable = table.getAllLeafColumns().filter((c) => c.columnDef.meta?.filter);
  const active = filterable.filter((c) => (view.filters[c.id] ?? []).length > 0);
  const count =
    countText ??
    (shown === total ? `${total} ${noun(total)}` : `${shown} of ${total} ${noun(total)}`);
  const [status, announce] = useAnnouncer();
  useSettledAnnounce(count, announce);
  const [searching, setSearching] = useState(false);
  const phone = useIsMobile();
  // `filterInView`: a phone's header line is short, so the Filter button steps into View, one row down.
  const menuFilter = phone && filterInView && filterable.length > 0;
  const filterBody = (
    <>
      {filterable.map((c, i) => (
        <Fragment key={c.id}>
          {i === 0 ? null : <DropdownMenuSeparator />}
          <FilterItems
            chosen={view.filters[c.id] ?? []}
            column={c}
            onChoose={(values) => setFilter(c.id, values)}
            served={served}
          />
        </Fragment>
      ))}
      {active.length === 0 ? null : (
        <>
          <DropdownMenuSeparator />
          <DropdownMenuItem
            onClick={() =>
              onView({
                ...view,
                filters: pageFilters(
                  view,
                  filterable.map((c) => c.id),
                ),
              })
            }
          >
            <XIcon /> Clear filters
          </DropdownMenuItem>
        </>
      )}
    </>
  );

  const filterTrigger = (
    <Button
      aria-label={active.length === 0 ? undefined : `Filter, ${active.length} applied`}
      className={cn(
        "relative",
        COMPACT_ICON,
        BESIDE_SEARCH,
        // Compact, a filter that holds tints the icon itself, as the chips it stands for are gone.
        active.length > 0 && "@max-3xl/toolbar:bg-accent @max-3xl/toolbar:text-accent-foreground",
      )}
      size="header"
      variant="ghost"
    >
      <PlusIcon className="@max-3xl/toolbar:hidden" />
      <ListFilterIcon className="@3xl/toolbar:hidden" />
      <span className="@max-3xl/toolbar:sr-only">Filter</span>
      {active.length === 0 ? null : (
        <span
          aria-hidden="true"
          className="absolute top-1 right-1 size-1.5 rounded-full bg-primary @3xl/toolbar:hidden pointer-coarse:top-2.5 pointer-coarse:right-2.5"
        />
      )}
    </Button>
  );
  const sortValue = sortChoice(
    view.sort,
    sortable.map((c) => c.id),
    defaultSort,
  );
  const sortedBy = sortable.find((c) => sortValue.startsWith(`${c.id}:`));
  const viewHolds = sortedBy !== undefined || (menuFilter && active.length > 0);
  const held = [
    sortedBy === undefined ? null : `sorted by ${sortedBy.columnDef.meta?.label}`,
    menuFilter && active.length > 0 ? `${active.length} filtered` : null,
  ].filter((part) => part !== null);
  const viewLabel = held.length === 0 ? undefined : `View, ${held.join(", ")}`;
  const viewTrigger = (
    <Button
      aria-label={viewLabel}
      className={cn(
        COMPACT_ICON,
        // A sort that holds tints the trigger, as a filter does: the menu closed, the order still says it is not the page's.
        viewHolds && "bg-accent text-accent-foreground",
      )}
      size="header"
      variant="outline"
    >
      <SlidersHorizontalIcon />
      <span className="@max-3xl/toolbar:sr-only">View</span>
      <ChevronDownIcon className="@max-3xl/toolbar:hidden" data-icon="inline-end" />
      {viewHolds ? (
        <span
          aria-hidden="true"
          className="absolute top-1 right-1 size-1.5 rounded-full bg-primary @3xl/toolbar:hidden pointer-coarse:top-2.5 pointer-coarse:right-2.5"
        />
      ) : null}
    </Button>
  );
  // A search that holds keeps the field open: a filtered list never hides why it is short.
  const open = searching || view.q !== "";
  const box = useRef<HTMLDivElement>(null);
  const bar = useRef<HTMLDivElement>(null);

  // An open search takes the whole line, so nothing is held for it.
  useHeldWidth(box, bar, phone && !open);
  const menuTools = phone ? secondary : [];
  const barTools = phone ? [] : secondary;
  // A page action given for a phone (`phoneTool`) takes the View menu's first row there, and the page's own `tools`
  // leave the header line, which the title then keeps to itself.
  const inView = phone && phoneTool !== undefined;
  // Columns says what a reader can change: two columns or more besides the row's own (the primary, which names the
  // row), or one hidden to bring back. A lone column to hide is no choice worth a section on a phone's short sheet.
  // Held while the menu is open, so a tick never takes the section away under the finger.
  const columnsNow =
    hideable.filter((c) => c.id !== primary && !empty.includes(c.id)).length > 1 ||
    hideable.some((c) => !c.getIsVisible() && !empty.includes(c.id));
  const [columnsHeld, setColumnsHeld] = useState<boolean | null>(null);
  const columns = (columnsHeld ?? columnsNow) ? hideable : [];
  const viewSections =
    sortable.length > 0 || groups.length > 0 || columns.length > 0 || widths !== undefined;
  return (
    <div className="@container/toolbar w-full min-w-0" ref={box}>
      <div
        className="group/bar flex items-center gap-0.5 @max-3xl/toolbar:justify-end @3xl/toolbar:gap-2"
        data-search={open ? "open" : "closed"}
        ref={bar}
      >
        <Search
          label={searchLabel}
          settle={settle}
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
          <DropdownMenu>
            <DropdownMenuTrigger render={filterTrigger} />
            <DropdownMenuContent align="start" className="max-h-96 min-w-52">
              {filterBody}
            </DropdownMenuContent>
          </DropdownMenu>
        )}
        <span className="inline-flex h-header-control items-center whitespace-nowrap text-sm text-muted-foreground tabular-nums @max-3xl/toolbar:hidden">
          {countText === undefined ? (
            // One flex item, so the spaces between the counts and the words stay.
            <span>
              {shown === total ? null : (
                <>
                  <Count value={shown} /> of{" "}
                </>
              )}
              <Count value={total} /> {noun(total)}
            </span>
          ) : (
            countText
          )}
        </span>
        <p aria-live="polite" className="sr-only" role="status">
          {status}
        </p>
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
          {!viewSections &&
          menuTools.length === 0 &&
          selectAll === undefined &&
          phoneTool === undefined &&
          !menuFilter ? null : (
            <DropdownMenu onOpenChange={(on) => setColumnsHeld(on ? columnsNow : null)}>
              <DropdownMenuTrigger render={viewTrigger} />
              <DropdownMenuContent align="end" className="min-w-44">
                {menuTools.length === 0 &&
                selectAll === undefined &&
                phoneTool === undefined &&
                !menuFilter ? null : (
                  <>
                    <DropdownMenuGroup>
                      {phoneTool}
                      {menuTools.map((t) => (
                        <DropdownMenuItem key={t.id} onClick={t.onSelect}>
                          {t.icon} {t.label}
                        </DropdownMenuItem>
                      ))}
                      {selectAll === undefined ? null : (
                        <DropdownMenuItem onClick={selectAll.run}>
                          <ListChecksIcon /> Select all {selectAll.count}
                        </DropdownMenuItem>
                      )}
                      {menuFilter ? (
                        <DropdownMenuSub>
                          <DropdownMenuSubTrigger>
                            <ListFilterIcon /> Filter
                            {active.length === 0 ? null : (
                              <span className="text-muted-foreground"> · {active.length}</span>
                            )}
                          </DropdownMenuSubTrigger>
                          <DropdownMenuSubContent className="max-h-96 min-w-52">
                            {filterBody}
                          </DropdownMenuSubContent>
                        </DropdownMenuSub>
                      ) : null}
                    </DropdownMenuGroup>
                    {viewSections ? <DropdownMenuSeparator /> : null}
                  </>
                )}
                {sortable.length === 0 ? null : (
                  <DropdownMenuGroup>
                    <DropdownMenuLabel>Sort</DropdownMenuLabel>
                    <DropdownMenuRadioGroup
                      onValueChange={(value: string) =>
                        onView({ ...view, sort: sortOfChoice(value, defaultSort) })
                      }
                      value={sortValue}
                    >
                      <DropdownMenuRadioItem closeOnClick value={DEFAULT_SORT}>
                        Default
                      </DropdownMenuRadioItem>
                      {sortable.flatMap((c) =>
                        (["asc", "desc"] as const).map((dir, i) => (
                          <DropdownMenuRadioItem
                            closeOnClick
                            key={`${c.id}:${dir}`}
                            value={`${c.id}:${dir}`}
                          >
                            {c.columnDef.meta?.label}{" "}
                            <span className="text-muted-foreground">
                              {(c.columnDef.meta?.sortWords ?? ["ascending", "descending"])[i]}
                            </span>
                          </DropdownMenuRadioItem>
                        )),
                      )}
                    </DropdownMenuRadioGroup>
                  </DropdownMenuGroup>
                )}
                {sortable.length === 0 ||
                (groups.length === 0 && columns.length === 0 && widths === undefined) ? null : (
                  <DropdownMenuSeparator />
                )}
                {groups.length === 0 ? null : (
                  <DropdownMenuGroup>
                    <DropdownMenuLabel>Group by</DropdownMenuLabel>
                    <DropdownMenuRadioGroup
                      onValueChange={(value: string) =>
                        onView({ ...view, group: value === "" ? null : value })
                      }
                      value={view.group ?? ""}
                    >
                      {groups.map((g) => (
                        <DropdownMenuRadioItem key={g.id} value={g.id}>
                          {g.label}
                        </DropdownMenuRadioItem>
                      ))}
                      <DropdownMenuRadioItem value="">None</DropdownMenuRadioItem>
                    </DropdownMenuRadioGroup>
                  </DropdownMenuGroup>
                )}
                {groups.length === 0 || (columns.length === 0 && widths === undefined) ? null : (
                  <DropdownMenuSeparator />
                )}
                {columns.length === 0 ? null : (
                  <DropdownMenuGroup>
                    <DropdownMenuLabel>Columns</DropdownMenuLabel>
                    {columns.map((c) => {
                      const blankColumn = empty.includes(c.id);
                      return (
                        <DropdownMenuCheckboxItem
                          checked={c.getIsVisible()}
                          closeOnClick={false}
                          disabled={blankColumn}
                          key={c.id}
                          onCheckedChange={(on) => c.toggleVisibility(on)}
                        >
                          <span className="min-w-0 flex-1 truncate">{c.columnDef.meta?.label}</span>
                          {blankColumn ? (
                            <span className="pl-3 text-xs text-muted-foreground">empty</span>
                          ) : null}
                        </DropdownMenuCheckboxItem>
                      );
                    })}
                  </DropdownMenuGroup>
                )}
                {widths === undefined ? null : (
                  <>
                    {columns.length === 0 ? null : <DropdownMenuSeparator />}
                    <DropdownMenuItem disabled={!widths.held} onClick={widths.reset}>
                      <RotateCcwIcon /> Reset column widths
                    </DropdownMenuItem>
                  </>
                )}
              </DropdownMenuContent>
            </DropdownMenu>
          )}
        </div>
      </div>
    </div>
  );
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
export function useDataTable<T extends RowData>({
  name,
  label,
  rows,
  columns,
  rowId,
  view,
  onView,
  groups,
  defaultFolded = [],
  defaultHidden = [],
  defaultSort = [],
  searchLabel,
  noun,
  selectable = false,
  bulk,
  subRows,
  counted,
  rowLink,
  current = null,
  rowHint,
  rowName,
  rowFlash,
  rowAttention,
  empty,
  tools,
  secondaryTools,
  filterInView = false,
  remote,
  motion,
  phoneTool,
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
  /** Group row ids (`<column>:<value>`) folded on a first visit. */
  readonly defaultFolded?: readonly string[];
  readonly searchLabel: string;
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
  /** The page a row opens; null for a row that opens none. */
  readonly rowLink?: (row: T) => InAppLink | null;
  /** The row whose page is open beside the table (a side panel), by its id: drawn as the current one. */
  readonly current?: string | null;
  /**
   * What a row's control does or is beyond the cell text it wraps, which names it: screen readers hear it after the
   * name ("Open w1's chat"). Null when there is nothing to add.
   */
  readonly rowHint?: (row: T) => string | null;
  /** What a row's checkbox names it by ("Select Renew the domain"); without it, every checkbox reads "Select". */
  readonly rowName?: (row: T) => string;
  /**
   * The tone a row tints in while a live update's change to it is fresh (`useLiveChanges`); undefined for a row that
   * is not marked. The tint fades with the mark.
   */
  readonly rowFlash?: (row: T) => FlashTone | undefined;
  /**
   * How loudly a row calls for the owner while it stays true (stopped, stuck, waiting on a form): a hairline cursor
   * down the row's left edge and a faint tint in that tone. Undefined for a row that is fine, which stays neutral.
   */
  readonly rowAttention?: (row: T) => AttentionTone | undefined;
  /** The columns that start hidden until the reader shows them from the columns menu; their own choice then wins. */
  readonly defaultHidden?: readonly string[];
  /** The page's own order, its view's sort with nothing in the URL: what View's Sort → Default sets. */
  readonly defaultSort?: readonly SortKey[];
  /**
   * What the page says in place of the table when no row exists at all. Rows that exist but the search and filters
   * hide all get the table's own empty state: how many are hidden, and Clear filters.
   */
  readonly empty: TableEmptyContent;
  /**
   * The rows this page moves when they go and come back (`useListMotion`): a row it marks fades out and the rows after
   * it close up, a restored one opens its gap and holds a tint. Without it no row moves.
   */
  readonly motion?: ListMotion;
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
  /**
   * A list the server pages, filters and sorts: `rows` is one page of `total`, the filter menus' counts are the
   * server's `facets`, and the table neither filters nor sorts the rows itself (it would see only its page). The
   * toolbar then reads the server's total, and Clear filters asks again rather than filtering what it holds. A filter
   * the view holds on a column with no filter menu (a page's tabs) is the page's, never cleared by Clear filters.
   */
  readonly remote?:
    | {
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
      }
    | undefined;
}): {
  readonly toolbar: ReactNode;
  readonly body: ReactNode;
  /** The ids of the data rows on screen, in the order drawn: what a panel's next and previous step through. */
  readonly order: readonly string[];
  /** The floating selection bar's height, px, while it is on screen (some row is checked and the page has `bulk`
   * actions); 0 while it is not, or before it is measured. */
  readonly selectionHeight: number;
} {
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
  const [sizes, setSizes] = useStoredSizes(`workspace.table.${name}.widths`);
  // The table's width, px, once measured: what the column widths fit in.
  const [room, setRoom] = useState<number | null>(null);
  const [measureRoom] = useState(() => widthRef(setRoom));
  // A drag in progress changes the widths on screen only; its end keeps them.
  const dragging = useRef(false);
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
  const defOf = (id: string) => columns.find((c) => c.id === id);
  const { lastFlex, sized, sizedRoom } = layoutColumns(
    leaves.map((c) => ({
      held: c.getSize(),
      id: c.id,
      maxSize: defOf(c.id)?.maxSize,
      minSize: defOf(c.id)?.minSize,
      resizable: c.getCanResize(),
      size: defOf(c.id)?.size,
    })),
    primary,
    room,
    selectable,
  );
  const widths = phone ? null : fitSizes(sized, sizedRoom);
  const resizeOf = (column: (typeof leaves)[number], i: number): ResizeProps | undefined => {
    const own = sized.find((c) => c.id === column.id);
    if (widths === null || own === undefined || !own.resizable) {
      return undefined;
    }
    return {
      edge: lastFlex > i ? "end" : "start",
      max: own.max,
      min: own.min,
      onDrag: (on) => {
        dragging.current = on;
        if (!on) {
          setSizes(sizes);
        }
      },
      onReset: () => column.resetSize(),
      onWidth: (px) =>
        // The layout as drawn is kept with the new width: stored sizes the table cannot fit would be fitted down again.
        table.setColumnSizing((old) => ({
          ...old,
          ...Object.fromEntries(
            sized
              .filter((c) => c.resizable && widths[c.id] !== c.size)
              .map((c) => [c.id, widths[c.id] ?? c.size]),
          ),
          [own.id]: clampSize({ columns: sized, drawn: widths, room: sizedRoom }, own.id, px),
        })),
      width: widths[own.id] ?? own.size,
    };
  };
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
      empty={blankColumns.map((c) => c.id)}
      groups={groups}
      hideable={hideable}
      defaultSort={defaultSort}
      sortable={sortable}
      widths={
        widths === null || !sized.some((c) => c.resizable)
          ? undefined
          : { held: sized.some((c) => c.id in sizes), reset: () => table.resetColumnSizing(true) }
      }
      noun={noun}
      onView={onView}
      searchLabel={searchLabel}
      served={remote?.facets}
      settle={remote !== undefined}
      shown={filtered}
      {...(remote?.count === undefined ? {} : { countText: remote.count })}
      secondary={secondaryTools?.(onScreen.map((r) => r.original)) ?? []}
      filterInView={filterInView}
      primary={primary}
      {...(phoneTool === undefined ? {} : { phoneTool })}
      selectAll={
        selectable && phone && bulk !== undefined && !allOn && onScreen.length > 0
          ? { count: onScreen.length, run: () => selection.pickAll(true) }
          : undefined
      }
      table={table}
      total={all}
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
          ref={measureRoom}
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
                    primary={primary}
                    row={row}
                    rowAttention={rowAttention}
                    rowFlash={rowFlash}
                    rowHint={rowHint}
                    rowName={rowName}
                    current={current === row.id}
                    rowLink={rowLink}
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
      {/* The bar rises 6 px as it fades in, and fades out faster; leaving, it keeps the count it last showed. */}
      <AnimatePresence>
        {chosen.length === 0 || bulk === undefined ? null : (
          <div
            className="pointer-events-none fixed inset-x-0 bottom-4 z-chrome flex justify-center px-4 max-md:bottom-[calc(4.5rem+env(safe-area-inset-bottom))] md:left-(--sidebar-width)"
            key="selection"
          >
            <m.div
              animate={{ opacity: 1, y: 0 }}
              aria-label="Selection"
              className="pointer-events-auto flex flex-wrap items-center gap-2 rounded-xl border bg-popover px-3 py-2 shadow-lg"
              exit={{
                opacity: 0,
                y: 6,
                transition: { duration: MOTION_FAST_S, ease: MOTION_EASE_MOVE },
              }}
              initial={{ opacity: 0, y: 6 }}
              ref={measureSelection}
              role="toolbar"
              transition={{ duration: MOTION_DURATION_S, ease: MOTION_EASE }}
            >
              <span className="px-1 text-sm font-medium tabular-nums">
                {everything ? (
                  <>
                    All <Count value={all} />
                  </>
                ) : (
                  <Count value={chosen.length} />
                )}{" "}
                selected
              </span>
              {phone && !allOn ? (
                <Button onClick={() => selection.pickAll(true)} size="sm" variant="link">
                  Select all {onScreen.length}
                </Button>
              ) : null}
              {more ? (
                <Button onClick={selection.toggleEverything} size="sm" variant="link">
                  {everything
                    ? `Only this page's ${chosen.length}`
                    : `Select all ${all} ${noun(all)}`}
                </Button>
              ) : null}
              {bulk(
                chosen.map((r) => r.original),
                clear,
                everything,
              )}
              <Button onClick={clear} size="sm" variant="ghost">
                Clear
              </Button>
            </m.div>
          </div>
        )}
      </AnimatePresence>
    </>
  );
  return {
    body,
    order: onScreen.map((r) => r.id),
    selectionHeight: chosen.length > 0 && bulk !== undefined ? selectionHeight : 0,
    toolbar,
  };
}

/**
 * The table's place with no row drawn: the page's own empty state when no row exists, else how many rows the search
 * and filters hide, with Clear filters (search and filters only: the grouping and sort stay).
 */
function NoRows({
  empty,
  filterable,
  total,
  noun,
  view,
  onView,
  remote,
}: {
  readonly empty: TableEmptyContent;
  /** The columns with a filter menu: a remote list's other filters are its page's own. */
  readonly filterable: readonly string[];
  readonly total: number;
  readonly noun: (count: number) => string;
  readonly view: View;
  readonly onView: (view: View) => void;
  /** A server-driven list: `total` is already what the search and the filters leave, never a count to hide. */
  readonly remote?:
    | {
        readonly empty?: boolean;
        readonly none?: TableEmptyContent | undefined;
        readonly defaults?: View["filters"] | undefined;
      }
    | undefined;
}) {
  const defaults = remote?.defaults;
  const { by, own, searched } = hiddenBy(view, filterable, remote !== undefined, defaults);
  if (total === 0 && (by === "" || remote?.empty === true)) {
    return <TableEmpty {...(remote?.empty !== true && remote?.none ? remote.none : empty)} />;
  }
  return (
    <TableEmpty
      action={
        by === "" ? undefined : (
          <Button
            className="pointer-coarse:h-11"
            onClick={() => onView({ ...view, filters: own, q: "" })}
            size="sm"
            variant="outline"
          >
            <XIcon /> {defaults === undefined ? "Clear filters" : "Reset filters"}
          </Button>
        )
      }
      description={
        remote === undefined
          ? `${total} ${noun(total)} ${total === 1 ? "is" : "are"} hidden${by === "" ? "" : ` by the ${by}`}.`
          : `Nothing matches the ${by}.`
      }
      icon={<FilterXIcon />}
      title={searched ? `No ${noun(0)} match “${view.q}”` : `No ${noun(0)} match`}
    />
  );
}

/**
 * A group row: spans the table, names the group's value and its count, and folds the group on click. It sticks under
 * the column header while its group scrolls by (under the page's header bar itself when `headless`: no header row is
 * drawn), until the next group's row covers it. A sticky cell leaves the table's collapsed borders behind: its bottom
 * rule is a shadow it carries.
 */
function GroupRow<T extends RowData>({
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
        <button
          aria-expanded={!folded}
          className="flex items-center gap-2 rounded-sm px-1 text-2xs font-semibold tracking-[0.08em] uppercase focus-visible:ring-3 focus-visible:ring-ring/50 focus-visible:outline-none pointer-coarse:min-h-11"
          onClick={() => fold(row.id)}
          type="button"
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
        </button>
      </td>
    </AnimatedItem>
  );
}

/**
 * The link in a row's primary cell. Its `::before` spans the whole cell (the cell is its positioned box), padding and a
 * phone's second line included, so a finger anywhere on the row's text block lands on the link. The row's other
 * controls stay out of its reach: the checkbox and actions have cells of their own, and a control on the second line
 * is drawn over the band.
 */
const PRIMARY =
  "block w-full min-w-0 rounded-md text-left outline-none focus-visible:ring-3 focus-visible:ring-ring/50 before:absolute before:inset-0 before:content-[''] [&>*]:relative";

/**
 * A row's action as a real link around its primary cell: a plain click follows it in the app, a modified one is the
 * browser's. Enter and Space both follow it. The cell's own text
 * names it; `hint` only describes it, so a screen reader still hears what the cell shows. The text sits over the
 * link's stretched band, so a pointer resting on it still reaches what it says on hover (a `title`).
 */
function PrimaryControl({
  link,
  current,
  hint,
  children,
}: {
  readonly link: InAppLink;
  readonly current: boolean;
  readonly hint: string | null;
  readonly children: ReactNode;
}) {
  const hintId = useId();
  const describedBy = hint === null ? undefined : hintId;
  return (
    <>
      <a
        aria-current={current ? "true" : undefined}
        aria-describedby={describedBy}
        className={PRIMARY}
        data-primary=""
        href={link.href}
        onClick={(event) => followInApp(event, link.follow)}
        onKeyDown={(event) => {
          if (event.key === " ") {
            event.preventDefault();
            link.follow();
          }
        }}
      >
        {children}
      </a>
      {hint === null ? null : (
        <span hidden={true} id={hintId}>
          {hint}
        </span>
      )}
    </>
  );
}

/** A row that calls for the owner, by how loudly. */
export type AttentionTone = "destructive" | "warn" | "info";

/** The cursor down the row's first cell and the faint tint under it, so one stuck row reads in a calm table. */
const ATTENTION: Readonly<Record<AttentionTone, string>> = {
  destructive:
    "bg-destructive-soft/40 [&>td:first-child]:shadow-[inset_2px_0_0_var(--danger-core)]",
  info: "bg-info-soft/40 [&>td:first-child]:shadow-[inset_2px_0_0_var(--info-core)]",
  warn: "bg-warn-soft/40 [&>td:first-child]:shadow-[inset_2px_0_0_var(--warn-core)]",
};

/** A changed row's soft fill, by the tone of what it changed to. */
export type FlashTone = "ok" | "warn" | "destructive" | "outline";

const FLASH: Readonly<Record<FlashTone, string>> = {
  destructive: "bg-destructive-soft hover:bg-destructive-soft",
  ok: "bg-ok-soft hover:bg-ok-soft",
  outline: "bg-muted hover:bg-muted",
  warn: "bg-warn-soft hover:bg-warn-soft",
};

/**
 * A data row: its cells, a checkbox when selectable, its action on a control in its primary cell (a click elsewhere on
 * the row works it too), and on a phone its `aside` cells on a line under the primary cell's text.
 */
function BodyRow<T extends RowData>({
  row,
  aside,
  primary,
  selectable,
  tapToSelect,
  rowLink,
  rowHint,
  rowName,
  rowFlash,
  rowAttention,
  selected,
  current,
  onSelect,
}: {
  /** Its page is open beside the table. */
  readonly current: boolean;
  readonly row: ListRow<T>;
  /** The columns whose cells a phone draws under the primary cell's text. */
  readonly aside: readonly string[];
  /** The column whose cell carries the row's control. */
  readonly primary: string | undefined;
  readonly selectable: boolean;
  /** A tap anywhere in the checkbox's cell ticks the row (a phone's finger misses a 16px box); never reaches the row's link. */
  readonly tapToSelect: boolean;
  readonly rowLink: ((row: T) => InAppLink | null) | undefined;
  readonly rowHint: ((row: T) => string | null) | undefined;
  readonly rowName: ((row: T) => string) | undefined;
  readonly rowFlash: ((row: T) => FlashTone | undefined) | undefined;
  readonly rowAttention: ((row: T) => AttentionTone | undefined) | undefined;
  readonly selected: boolean;
  /** Check or uncheck the row; `range` (a shift-click) sets every row on screen from the last one clicked to it. */
  readonly onSelect: (id: string, on: boolean, range: boolean) => void;
}) {
  const link = rowLink?.(row.original) ?? null;
  const flash = rowFlash?.(row.original);
  const attention = rowAttention?.(row.original);
  // A column the table is grouped by says its value on the group row: its cell draws nothing under it, unless it says
  // more than that value (`keepWhenGrouped`) or carries the row's control.
  const quiet = (cell: Cell<Features, T, unknown>) =>
    cell.column.getIsGrouped() &&
    cell.column.id !== primary &&
    cell.column.columnDef.meta?.keepWhenGrouped !== true;
  // A cell its column draws as nothing (a status its group already says) is left out of the line, as a blank one is.
  const second = row
    .getAllCells()
    .filter((cell) => aside.includes(cell.column.id) && !quiet(cell) && !blank(cell.getValue()))
    .map((cell) => ({ cell, drawn: drawCell(cell) }))
    .filter(({ drawn }) => drawn !== null && drawn !== undefined && drawn !== false);
  return (
    <AnimatedItem
      as="tr"
      className={cn(
        "border-b border-border-faint last:border-0",
        link !== null &&
          "cursor-pointer hover:bg-muted/70 has-[[data-primary]:focus-visible]:bg-muted/70",
        link === null && "outline-none focus:bg-muted/70",
        attention !== undefined && ATTENTION[attention],
        attention !== undefined && "[&_.text-subtle-foreground]:text-muted-foreground",
        // After the attention tint, so a selected loud row still shows it is selected.
        selected && "bg-accent/60 [&_.text-subtle-foreground]:text-muted-foreground",
        current &&
          "bg-accent hover:bg-accent [&_.text-subtle-foreground]:text-muted-foreground [&>td:first-child]:shadow-[inset_2px_0_0_var(--primary)]",
        "transition-colors duration-(--motion-slow) ease-move",
        flash !== undefined && FLASH[flash],
      )}
      data-changed={flash}
      data-row={row.id}
      itemKey={row.id}
      onClick={(event) => {
        // A click in a portalled menu bubbles here through React, though the menu is outside the row.
        const inside = event.target instanceof Node && event.currentTarget.contains(event.target);
        if (link !== null && inside && !onControl(event)) {
          event.currentTarget.querySelector<HTMLElement>("[data-primary]")?.click();
        }
      }}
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
                  onSelect(row.id, !selected, event.shiftKey);
                }
              : undefined
          }
        >
          <Checkbox
            aria-label={rowName === undefined ? "Select" : `Select ${rowName(row.original)}`}
            checked={selected}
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
          {quiet(cell) ? null : link !== null && cell.column.id === primary ? (
            <PrimaryControl current={current} hint={rowHint?.(row.original) ?? null} link={link}>
              <CellContent cell={cell} />
            </PrimaryControl>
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
                    <span className="mr-1">{foldLabelOf(c.column, row.original)} </span>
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
