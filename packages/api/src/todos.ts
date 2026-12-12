import { keepPreviousData, queryOptions } from "@tanstack/react-query";
import { getApiTodos, getApiTodosIds } from "./client/sdk.gen";
import type { GetApiTodosData, Snapshot } from "./client/types.gen";
import { LOADER_FRESH_MS, shown } from "./snapshot";

/**
 * Whether the todos are on: Vigie, their only store, is switched on and the workspace shows them. Every todo surface
 * (the Inbox and its rail entry, the Brief's todo pins) and every read of `/api/todos` waits on it.
 */
export function todosOn(snapshot: Snapshot): boolean {
  return shown(snapshot, "todos");
}

/** What the Inbox's view says of a request: the table view's filters, search words and sort keys (`View` in core). */
export type TodosView = {
  readonly filters: Readonly<Record<string, readonly string[]>>;
  readonly q: string;
  readonly sort: readonly { readonly id: string; readonly desc: boolean }[];
};

/** What `GET /api/todos` takes: the request the Inbox's view becomes, one page at a time. */
type TodosQuery = GetApiTodosData["query"];

/** The rows a page holds when the request names none, and how many the Inbox asks for unless told otherwise. */
export const TODOS_PAGE = 50;

/** The page sizes the Inbox's pager offers. */
export const PAGE_SIZES = [25, 50, 100] as const;

/**
 * The filters the server answers: the Inbox's six. A filter the view holds without one has no server answer and is
 * not sent.
 */
const SERVER_FILTERS: readonly string[] = ["band", "age", "source", "level", "state", "commitment"];

/** The sort keys the server takes. A view key without one is not sent: the server refuses a key it cannot order by. */
const SERVER_SORTS: readonly string[] = ["level", "state", "age", "source", "title"];

/**
 * `GET /api/todos`' query for a view: each server filter as a comma list, the words, the sort keys in order (`-` for
 * descending), and the page size. The search and the filters are the server's: the page sends them, it never applies
 * them to what it already holds.
 */
export function todosQuery(project: string, view: TodosView, limit = TODOS_PAGE): TodosQuery {
  const query: TodosQuery = { limit, project };
  for (const [id, values] of Object.entries(view.filters)) {
    if (SERVER_FILTERS.includes(id) && values.length > 0) {
      query[id as "band" | "age" | "level" | "source" | "state" | "commitment"] = values.join(",");
    }
  }
  if (view.q !== "") {
    query.q = view.q;
  }
  const sort = view.sort
    .filter((key) => SERVER_SORTS.includes(key.id))
    .map((key) => `${key.desc ? "-" : ""}${key.id}`)
    .join(",");
  if (sort !== "") {
    query.sort = sort;
  }
  return query;
}

/** Every todo read hangs under one key root, so one action's refetch reaches the badge, the strip and the pages. */
export const todosKey = (project: string) => ["todos", project] as const;

/**
 * The workspace's counts alone, no row: the rail's Inbox badge. The server's `summary` counts the unseen todos in
 * Needs you, so the shell never loads the list to count it.
 */
export function todosSummaryQuery(project: string) {
  return queryOptions({
    queryFn: async ({ signal }) =>
      (
        await getApiTodos({
          query: { limit: 0, project },
          signal,
          throwOnError: true,
        })
      ).data,
    queryKey: [...todosKey(project), "summary"],
    select: (page) => page.summary,
    staleTime: LOADER_FRESH_MS,
  });
}

/**
 * One page of the Inbox: the view as one request, `size` rows after the first `(page - 1) * size`, so page 5 reads only
 * its own rows. It carries the total the pager counts pages from and the counts the band tabs and the filter menus
 * read. While another page loads, the one on screen stays (no blank table between two pages).
 */
export function inboxQuery(project: string, view: TodosView, page: number, size: number) {
  const query: TodosQuery = { ...todosQuery(project, view, size), offset: (page - 1) * size };
  return queryOptions({
    placeholderData: keepPreviousData,
    queryFn: async ({ signal }) =>
      (
        await getApiTodos({
          query,
          signal,
          throwOnError: true,
        })
      ).data,
    queryKey: [...todosKey(project), "page", query],
    staleTime: LOADER_FRESH_MS,
  });
}

/** Every todo the view's filters match, on every page, by id: what "select all matching" acts on. */
export async function matchingTodos(project: string, view: TodosView) {
  const { limit: _limit, sort: _sort, ...filters } = todosQuery(project, view);
  return (await getApiTodosIds({ query: filters, throwOnError: true })).data;
}
