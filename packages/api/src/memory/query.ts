import {
  type InfiniteData,
  infiniteQueryOptions,
  type QueryClient,
  useQueryClient,
} from "@tanstack/react-query";
import { getApiMemoryInfiniteQueryKey } from "../client/@tanstack/react-query.gen";
import { getApiMemory, postApiMemoryByIdDelete } from "../client/sdk.gen";
import type { MemoryPage, MemoryRow } from "../client/types.gen";

/** The memory sources, as overlordd names them. */
export const MEMORY_SOURCES = ["subject", "note", "pin", "session", "retain"] as const;
export type MemorySource = (typeof MEMORY_SOURCES)[number];

/** Rows one read asks for: overlordd's default page. A listing reads the next page from the rows already loaded. */
export const MEMORY_PAGE = 20;

/** Every page of one read a reader loaded, the first first. */
export type MemoryPages = InfiniteData<MemoryPage, number>;

/** What the Memory page asks for: a search text (empty: list newest first), the sources kept (none: all) and a lower time bound in epoch seconds. */
export type MemoryParams = {
  readonly q: string;
  readonly sources: readonly MemorySource[];
  readonly since: number | null;
};

/**
 * The workspace's memory rows for `params`: one read per distinct search and filter. A listing has pages, the next one
 * read from the offset the loaded rows reach until they reach its total; a search is one ranked page.
 */
export function memoryQuery(project: string, params: MemoryParams) {
  const query = {
    project,
    ...(params.q === "" ? {} : { q: params.q }),
    ...(params.sources.length === 0 ? {} : { source: params.sources.join(",") }),
    ...(params.since === null ? {} : { since: params.since }),
    limit: MEMORY_PAGE,
  };
  return infiniteQueryOptions<MemoryPage, Error, MemoryPages, readonly unknown[], number>({
    getNextPageParam: (last, pages) => {
      const at = pages.reduce((n, page) => n + page.rows.length, 0);
      return last.query === "" && last.rows.length > 0 && at < last.total ? at : undefined;
    },
    initialPageParam: 0,
    queryFn: async ({ pageParam, signal }) =>
      (
        await getApiMemory({
          query: pageParam === 0 ? query : { ...query, offset: pageParam },
          signal,
          throwOnError: true,
        })
      ).data,
    queryKey: getApiMemoryInfiniteQueryKey({ query }),
  });
}

function refreshMemory(queryClient: QueryClient): Promise<void> {
  return queryClient.invalidateQueries({ queryKey: [{ _id: "getApiMemory" }] });
}

/** Delete one retained row (overlordd refuses a derived one, in words), then read every memory list again. Throws overlordd's refusal. */
export function useDeleteMemoryRow(project: string): (row: MemoryRow) => Promise<void> {
  const queryClient = useQueryClient();
  return async (row) => {
    try {
      await postApiMemoryByIdDelete({
        path: { id: row.id },
        query: { project },
        throwOnError: true,
      });
    } finally {
      await refreshMemory(queryClient);
    }
  };
}
