import type { View } from "./view";

/**
 * A column's distinct values with their row counts, most frequent first: a list value counts once for each of its
 * items, and values that read the same (`1` and `"1"`, a missing value and `""`) are one.
 */
export function valueCounts(
  unique: ReadonlyMap<unknown, number>,
): readonly (readonly [string, number])[] {
  return [...unique.entries()]
    .flatMap(([value, n]): [string, number][] =>
      Array.isArray(value)
        ? value.map((v): [string, number] => [String(v), n])
        : [[String(value ?? ""), n]],
    )
    .reduce<[string, number][]>((all, [value, n]) => {
      const seen = all.find(([v]) => v === value);
      if (seen === undefined) {
        all.push([value, n]);
      } else {
        seen[1] += n;
      }
      return all;
    }, [])
    .toSorted((a, b) => b[1] - a[1]);
}

/** The view with column `id`'s filter set to `values`; no value drops the filter. */
export function setColumnFilter(view: View, id: string, values: string[]): View {
  const { [id]: _dropped, ...rest } = view.filters;
  return { ...view, filters: values.length === 0 ? rest : { ...rest, [id]: values } };
}

/** Whether two filter sets hold the same values per column, in any order; an empty list is no filter. */
export function sameFilters(a: View["filters"], b: View["filters"]): boolean {
  const norm = (f: View["filters"]) =>
    JSON.stringify(
      Object.entries(f)
        .filter(([, values]) => values.length > 0)
        .map(([id, values]) => [id, [...values].sort()])
        .sort(([x], [y]) => String(x).localeCompare(String(y))),
    );
  return norm(a) === norm(b);
}

/** The view's filters on columns with no filter menu: the page's own (a tab), which Clear filters leaves in place. */
export function pageFilters(view: View, filterable: readonly string[]): View["filters"] {
  return Object.fromEntries(
    Object.entries(view.filters).filter(([id]) => !filterable.includes(id)),
  );
}

/** What hides the rows of a table that draws none: the reader's search, and filters beyond the page's own. */
export type HiddenBy = {
  readonly searched: boolean;
  /** The filters Clear filters leaves: the page's defaults, or (a remote list) those on columns with no menu. */
  readonly own: View["filters"];
  readonly filtered: boolean;
  /** "search", "filters" or "search and filters"; empty when nothing the reader set hides a row. */
  readonly by: string;
};

/**
 * Why a table draws no row. `filterable` are the columns with a filter menu: a remote list's other filters are its
 * page's own. `defaults` are a remote list's default filters, which an empty result under other filters offers to go
 * back to.
 */
export function hiddenBy(
  view: View,
  filterable: readonly string[],
  remote: boolean,
  defaults: View["filters"] | undefined,
): HiddenBy {
  const searched = view.q !== "";
  const own = defaults ?? (remote ? pageFilters(view, filterable) : {});
  const filtered =
    defaults === undefined
      ? Object.entries(view.filters).some(([id, values]) => !(id in own) && values.length > 0)
      : !sameFilters(view.filters, defaults);
  const by = [searched ? "search" : null, filtered ? "filters" : null]
    .filter((part) => part !== null)
    .join(" and ");
  return { by, filtered, own, searched };
}

/** Rows and every row nested under them, depth first. */
export function flattenRows<T>(
  rows: readonly T[],
  subRows: (row: T) => readonly T[],
): readonly T[] {
  return rows.flatMap((row) => [row, ...flattenRows(subRows(row), subRows)]);
}
