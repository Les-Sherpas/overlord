import type { View } from "./view";

/** A change a table reports: the new value, or a function of the old one (TanStack's `Updater`). */
type Updater<T> = T | ((old: T) => T);

function functionalUpdate<T>(updater: Updater<T>, input: T): T {
  return typeof updater === "function" ? (updater as (old: T) => T)(input) : updater;
}

type ColumnFilters = { id: string; value: unknown }[];

/** The page's view as a table's controlled state, and the handlers that turn the table's updates back into a view. */
export type ViewTableOptions = {
  readonly state: {
    readonly columnFilters: ColumnFilters;
    readonly globalFilter: string;
    readonly grouping: string[];
    readonly sorting: { id: string; desc: boolean }[];
  };
  readonly onColumnFiltersChange: (updater: Updater<ColumnFilters>) => void;
  readonly onGlobalFilterChange: (updater: Updater<string>) => void;
  readonly onGroupingChange: (updater: Updater<string[]>) => void;
  readonly onSortingChange: (updater: Updater<{ id: string; desc: boolean }[]>) => void;
};

export function viewTableOptions(view: View, onView: (view: View) => void): ViewTableOptions {
  const columnFilters = Object.entries(view.filters).map(([id, value]) => ({
    id,
    value: [...value],
  }));
  const grouping = view.group === null ? [] : [view.group];
  return {
    onColumnFiltersChange: (updater) => {
      const next = functionalUpdate(updater, columnFilters);
      onView({
        ...view,
        filters: Object.fromEntries(
          next.map((f) => [f.id, Array.isArray(f.value) ? f.value.map(String) : []]),
        ),
      });
    },
    onGlobalFilterChange: (updater) => onView({ ...view, q: functionalUpdate(updater, view.q) }),
    onGroupingChange: (updater) => {
      const next = functionalUpdate(updater, grouping);
      onView({ ...view, group: next[0] ?? null });
    },
    onSortingChange: (updater) =>
      onView({ ...view, sort: functionalUpdate(updater, [...view.sort]) }),
    state: { columnFilters, globalFilter: view.q, grouping, sorting: [...view.sort] },
  };
}
