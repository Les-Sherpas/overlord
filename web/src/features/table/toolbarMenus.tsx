"use no memo";

// TanStack Table keeps its state in a store and hands back the same table object every render: the React compiler
// would memoize what the builder methods (`getRowModel`, `getIsSorted`…) returned and draw a stale table.

import { pageFilters } from "@overlord/core/table/filters";
import { DEFAULT_SORT, sortOfChoice } from "@overlord/core/table/sortChoice";
import type { SortKey, View } from "@overlord/core/table/view";
import type { RowData } from "@tanstack/react-table";
import { cn } from "cn";
import {
  ChevronDownIcon,
  ListChecksIcon,
  ListFilterIcon,
  PlusIcon,
  RotateCcwIcon,
  SlidersHorizontalIcon,
  XIcon,
} from "lucide-react";
import { Fragment, type ReactNode } from "react";
import { Button } from "@/components/ui/button";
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
import { BESIDE_SEARCH, COMPACT_ICON, type SecondaryTool } from "./compact";
import { type Facets, FilterItems } from "./filters";
import type { ListColumn } from "./listTypes";
import { tableText } from "./table.i18n";

/** The toolbar's view of the filters: every filterable column, the ones that hold, and how to set one. */
export type ToolbarFilters<T extends RowData> = {
  readonly filterable: readonly ListColumn<T>[];
  readonly active: readonly ListColumn<T>[];
  readonly setFilter: (id: string, values: string[]) => void;
  readonly served?: Facets | undefined;
};

/** The filter menu's items, in the Filter button's menu or View's Filter submenu: each column's values, then Clear filters. */
function FilterMenuItems<T extends RowData>({
  filters,
  view,
  onView,
}: {
  readonly filters: ToolbarFilters<T>;
  readonly view: View;
  readonly onView: (view: View) => void;
}) {
  const { filterable, active, setFilter, served } = filters;
  return (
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
            <XIcon /> {tableText("clearFilters")}
          </DropdownMenuItem>
        </>
      )}
    </>
  );
}

/** The Filter button: + Filter in full, a funnel when compact, dotted while `active` filters hold. */
export function FilterMenu<T extends RowData>({
  filters,
  view,
  onView,
}: {
  readonly filters: ToolbarFilters<T>;
  readonly view: View;
  readonly onView: (view: View) => void;
}) {
  const active = filters.active.length;
  return (
    <DropdownMenu>
      <DropdownMenuTrigger
        render={
          <Button
            aria-label={active === 0 ? undefined : tableText("filterApplied", { n: active })}
            className={cn(
              "relative",
              COMPACT_ICON,
              BESIDE_SEARCH,
              // Compact, a filter that holds tints the icon itself, as the chips it stands for are gone.
              active > 0 && "@max-3xl/toolbar:bg-accent @max-3xl/toolbar:text-accent-foreground",
            )}
            size="header"
            variant="ghost"
          >
            <PlusIcon className="@max-3xl/toolbar:hidden" />
            <ListFilterIcon className="@3xl/toolbar:hidden" />
            <span className="@max-3xl/toolbar:sr-only">{tableText("filter")}</span>
            {active === 0 ? null : (
              <span
                aria-hidden="true"
                className="absolute top-1 right-1 size-1.5 rounded-full bg-primary @3xl/toolbar:hidden pointer-coarse:top-2.5 pointer-coarse:right-2.5"
              />
            )}
          </Button>
        }
      />
      <DropdownMenuContent align="start" className="max-h-96 min-w-52">
        <FilterMenuItems filters={filters} onView={onView} view={view} />
      </DropdownMenuContent>
    </DropdownMenu>
  );
}

/** View's Sort: the page's own order, then each sortable column up and down. */
function SortMenuGroup<T extends RowData>({
  sortable,
  defaultSort,
  value,
  view,
  onView,
}: {
  readonly sortable: readonly ListColumn<T>[];
  readonly defaultSort: readonly SortKey[];
  /** The radio value the view's sort reads as (`sortChoice`). */
  readonly value: string;
  readonly view: View;
  readonly onView: (view: View) => void;
}) {
  return (
    <DropdownMenuGroup>
      <DropdownMenuLabel>{tableText("sort")}</DropdownMenuLabel>
      <DropdownMenuRadioGroup
        onValueChange={(next: string) => onView({ ...view, sort: sortOfChoice(next, defaultSort) })}
        value={value}
      >
        <DropdownMenuRadioItem closeOnClick value={DEFAULT_SORT}>
          {tableText("default")}
        </DropdownMenuRadioItem>
        {sortable.flatMap((c) =>
          (["asc", "desc"] as const).map((dir, i) => (
            <DropdownMenuRadioItem closeOnClick key={`${c.id}:${dir}`} value={`${c.id}:${dir}`}>
              {c.columnDef.meta?.label}{" "}
              <span className="text-muted-foreground">
                {c.columnDef.meta?.sortWords?.[i] ??
                  tableText(dir === "asc" ? "ascending" : "descending")}
              </span>
            </DropdownMenuRadioItem>
          )),
        )}
      </DropdownMenuRadioGroup>
    </DropdownMenuGroup>
  );
}

/** View's Group by: each grouping the page offers, and None. */
function GroupByMenuGroup({
  groups,
  view,
  onView,
}: {
  readonly groups: readonly { readonly id: string; readonly label: string }[];
  readonly view: View;
  readonly onView: (view: View) => void;
}) {
  return (
    <DropdownMenuGroup>
      <DropdownMenuLabel>{tableText("groupBy")}</DropdownMenuLabel>
      <DropdownMenuRadioGroup
        onValueChange={(value: string) => onView({ ...view, group: value === "" ? null : value })}
        value={view.group ?? ""}
      >
        {groups.map((g) => (
          <DropdownMenuRadioItem key={g.id} value={g.id}>
            {g.label}
          </DropdownMenuRadioItem>
        ))}
        <DropdownMenuRadioItem value="">{tableText("none")}</DropdownMenuRadioItem>
      </DropdownMenuRadioGroup>
    </DropdownMenuGroup>
  );
}

/** View's Columns: a checkbox per hideable column, a column empty in every row (`empty`) unchecked and disabled. */
function ColumnsMenuGroup<T extends RowData>({
  columns,
  empty,
}: {
  readonly columns: readonly ListColumn<T>[];
  readonly empty: readonly string[];
}) {
  return (
    <DropdownMenuGroup>
      <DropdownMenuLabel>{tableText("columns")}</DropdownMenuLabel>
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
              <span className="pl-3 text-xs text-muted-foreground">{tableText("empty")}</span>
            ) : null}
          </DropdownMenuCheckboxItem>
        );
      })}
    </DropdownMenuGroup>
  );
}

/** What a phone reaches from View's first rows: the page's phone action, the tools that stepped aside, Select all, Filter. */
export type PhoneItems<T extends RowData> = {
  readonly phoneTool?: ReactNode;
  readonly menuTools: readonly SecondaryTool[];
  readonly selectAll: { readonly count: number; readonly run: () => void } | undefined;
  /** View's Filter submenu, on a phone whose Filter button stepped into View; null elsewhere. */
  readonly filters: ToolbarFilters<T> | null;
};

/** The phone's rows at the top of View; nothing when none is given. */
function PhoneMenuGroup<T extends RowData>({
  items,
  view,
  onView,
}: {
  readonly items: PhoneItems<T>;
  readonly view: View;
  readonly onView: (view: View) => void;
}) {
  const { phoneTool, menuTools, selectAll, filters } = items;
  return (
    <DropdownMenuGroup>
      {phoneTool}
      {menuTools.map((t) => (
        <DropdownMenuItem key={t.id} onClick={t.onSelect}>
          {t.icon} {t.label}
        </DropdownMenuItem>
      ))}
      {selectAll === undefined ? null : (
        <DropdownMenuItem onClick={selectAll.run}>
          <ListChecksIcon /> {tableText("selectAllCount", { n: selectAll.count })}
        </DropdownMenuItem>
      )}
      {filters === null ? null : (
        <DropdownMenuSub>
          <DropdownMenuSubTrigger>
            <ListFilterIcon /> {tableText("filter")}
            {filters.active.length === 0 ? null : (
              <span className="text-muted-foreground"> · {filters.active.length}</span>
            )}
          </DropdownMenuSubTrigger>
          <DropdownMenuSubContent className="max-h-96 min-w-52">
            <FilterMenuItems filters={filters} onView={onView} view={view} />
          </DropdownMenuSubContent>
        </DropdownMenuSub>
      )}
    </DropdownMenuGroup>
  );
}

/** Whether a phone's View has rows of its own above its sections. */
export function hasPhoneItems<T extends RowData>(items: PhoneItems<T>): boolean {
  return (
    items.menuTools.length > 0 ||
    items.selectAll !== undefined ||
    items.phoneTool !== undefined ||
    items.filters !== null
  );
}

/** View's sections: Sort, Group by, the columns and their widths. */
export type ViewSections<T extends RowData> = {
  readonly sortable: readonly ListColumn<T>[];
  readonly defaultSort: readonly SortKey[];
  /** The radio value the view's sort reads as (`sortChoice`). */
  readonly sortValue: string;
  readonly groups: readonly { readonly id: string; readonly label: string }[];
  /** The columns the menu offers: none while it offers no choice worth a section. */
  readonly columns: readonly ListColumn<T>[];
  readonly empty: readonly string[];
  /** The column widths the reader set (`held`), and putting every column back to its default; none on a phone. */
  readonly widths?: { readonly held: boolean; readonly reset: () => void } | undefined;
};

/** Whether View has any section at all. */
export function hasViewSections<T extends RowData>(sections: ViewSections<T>): boolean {
  return (
    sections.sortable.length > 0 ||
    sections.groups.length > 0 ||
    sections.columns.length > 0 ||
    sections.widths !== undefined
  );
}

/**
 * The View menu: a phone's rows first, then Sort, Group by, the columns menu and Reset column widths, a separator
 * between each two drawn. Its trigger is tinted and dotted while `holds` (a sort or a phone's filter holds).
 */
export function ViewMenu<T extends RowData>({
  phone,
  sections,
  view,
  onView,
  holds,
  label,
  onOpenChange,
}: {
  readonly phone: PhoneItems<T>;
  readonly sections: ViewSections<T>;
  readonly view: View;
  readonly onView: (view: View) => void;
  readonly holds: boolean;
  /** The trigger's accessible name while something holds; undefined leaves its text to name it. */
  readonly label: string | undefined;
  readonly onOpenChange: (open: boolean) => void;
}) {
  const { sortable, defaultSort, sortValue, groups, columns, empty, widths } = sections;
  return (
    <DropdownMenu onOpenChange={onOpenChange}>
      <DropdownMenuTrigger
        render={
          <Button
            aria-label={label}
            className={cn(
              COMPACT_ICON,
              // A sort that holds tints the trigger, as a filter does: the menu closed, the order still says it is not the page's.
              holds && "bg-accent text-accent-foreground",
            )}
            size="header"
            variant="outline"
          >
            <SlidersHorizontalIcon />
            <span className="@max-3xl/toolbar:sr-only">{tableText("view")}</span>
            <ChevronDownIcon className="@max-3xl/toolbar:hidden" data-icon="inline-end" />
            {holds ? (
              <span
                aria-hidden="true"
                className="absolute top-1 right-1 size-1.5 rounded-full bg-primary @3xl/toolbar:hidden pointer-coarse:top-2.5 pointer-coarse:right-2.5"
              />
            ) : null}
          </Button>
        }
      />
      <DropdownMenuContent align="end" className="min-w-44">
        {hasPhoneItems(phone) ? (
          <>
            <PhoneMenuGroup items={phone} onView={onView} view={view} />
            {hasViewSections(sections) ? <DropdownMenuSeparator /> : null}
          </>
        ) : null}
        {sortable.length === 0 ? null : (
          <SortMenuGroup
            defaultSort={defaultSort}
            onView={onView}
            sortable={sortable}
            value={sortValue}
            view={view}
          />
        )}
        {sortable.length === 0 ||
        (groups.length === 0 && columns.length === 0 && widths === undefined) ? null : (
          <DropdownMenuSeparator />
        )}
        {groups.length === 0 ? null : (
          <GroupByMenuGroup groups={groups} onView={onView} view={view} />
        )}
        {groups.length === 0 || (columns.length === 0 && widths === undefined) ? null : (
          <DropdownMenuSeparator />
        )}
        {columns.length === 0 ? null : <ColumnsMenuGroup columns={columns} empty={empty} />}
        {widths === undefined ? null : (
          <>
            {columns.length === 0 ? null : <DropdownMenuSeparator />}
            <DropdownMenuItem disabled={!widths.held} onClick={widths.reset}>
              <RotateCcwIcon /> {tableText("resetColumnWidths")}
            </DropdownMenuItem>
          </>
        )}
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
