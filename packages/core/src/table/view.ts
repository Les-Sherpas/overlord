import { z } from "zod";

/** One sort key: a column, descending or not. */
export type SortKey = { readonly id: string; readonly desc: boolean };

/**
 * What a list page shows: the search, each column filter's chosen values, the sort keys in order, and the column rows
 * are grouped by (null: not grouped).
 */
export type View = {
  readonly q: string;
  readonly filters: Readonly<Record<string, readonly string[]>>;
  readonly sort: readonly SortKey[];
  readonly group: string | null;
};

/**
 * The view as a list page's search params, so a view is a link: `q`, `f` (`col:v1,v2;col2:v`, values URI-encoded),
 * `sort` (`-age,level`, `-` for descending) and `group` (`none` for no grouping). A param that does not fit reads as
 * absent, so a mangled link still opens the page on its default view.
 */
export const viewSearch = z.object({
  f: z.string().optional().catch(undefined),
  group: z.string().optional().catch(undefined),
  q: z.string().optional().catch(undefined),
  sort: z.string().optional().catch(undefined),
});
export type ViewSearch = z.infer<typeof viewSearch>;

/**
 * How an empty value (a ticket no session holds, offered as "none") is written, so a filter on it survives the URL. A
 * real `~`, which `encodeURIComponent` leaves as it is, is written `%7E`.
 */
const EMPTY = "~";

function readFilters(f: string): Record<string, string[]> {
  const filters: Record<string, string[]> = {};
  for (const part of f.split(";")) {
    const at = part.indexOf(":");
    const values = part
      .slice(at + 1)
      .split(",")
      .filter((v) => v !== "")
      .map((v) => {
        if (v === EMPTY) {
          return "";
        }
        // The router hands the param decoded once; a stray `%` left in it must not take the page down.
        try {
          return decodeURIComponent(v);
        } catch {
          return v;
        }
      });
    if (at > 0 && values.length > 0) {
      filters[part.slice(0, at)] = values;
    }
  }
  return filters;
}

function readSort(sort: string): SortKey[] {
  return sort
    .split(",")
    .filter((k) => k !== "" && k !== "-")
    .map((k) => (k.startsWith("-") ? { desc: true, id: k.slice(1) } : { desc: false, id: k }));
}

function writeFilters(filters: View["filters"]): string {
  return Object.entries(filters)
    .filter(([, values]) => values.length > 0)
    .map(
      ([id, values]) =>
        `${id}:${values.map((v) => (v === "" ? EMPTY : encodeURIComponent(v).replaceAll("~", "%7E"))).join(",")}`,
    )
    .join(";");
}

function writeSort(sort: readonly SortKey[]): string {
  return sort.map((k) => `${k.desc ? "-" : ""}${k.id}`).join(",");
}

/** The view a page's search params name, each absent part taken from the page's `defaults`. */
export function readView(search: ViewSearch, defaults: View): View {
  let group = defaults.group;
  if (search.group !== undefined) {
    group = search.group === "none" ? null : search.group;
  }
  return {
    filters: search.f === undefined ? defaults.filters : readFilters(search.f),
    group,
    q: search.q ?? defaults.q,
    sort: search.sort === undefined ? defaults.sort : readSort(search.sort),
  };
}

/** `view` as search params, leaving out each part equal to the page's `defaults` so a default view has a bare URL. */
export function writeView(view: View, defaults: View): ViewSearch {
  const f = writeFilters(view.filters);
  const sort = writeSort(view.sort);
  return {
    f: f === writeFilters(defaults.filters) ? undefined : f,
    group: view.group === defaults.group ? undefined : (view.group ?? "none"),
    q: view.q === defaults.q ? undefined : view.q,
    sort: sort === writeSort(defaults.sort) ? undefined : sort,
  };
}

/** Search params that set no filter at all, a page's default ones included (the Inbox with its closed band too). */
const NO_FILTER = { f: "" } as const satisfies ViewSearch;

/**
 * A link from before a page's Show toggle (the Inbox's Show closed `closed=1`) became a
 * value of a filter its default view sets: the toggle on opens with no filter, the link's own filters kept instead
 * when it has some (none could name that column then); off, the link stands as it is. The toggle's param is dropped.
 */
export function fromToggle<
  K extends string,
  S extends ViewSearch & { readonly [k in K]?: 1 | undefined },
>(search: S, toggle: K): Omit<S, K> {
  const { [toggle]: on, ...rest } = search;
  return on === 1 && search.f === undefined ? { ...rest, ...NO_FILTER } : rest;
}
