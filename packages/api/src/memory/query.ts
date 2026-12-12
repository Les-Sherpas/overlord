import { type QueryClient, queryOptions, useQueryClient } from "@tanstack/react-query";
import { getApiMemoryQueryKey } from "../client/@tanstack/react-query.gen";
import { getApiMemory, postApiMemoryByIdDelete } from "../client/sdk.gen";
import type { MemoryRow } from "../client/types.gen";
import { sdkQuery } from "../query";

/** The memory sources, as overlordd names them. */
export const MEMORY_SOURCES = ["subject", "note", "pin", "session", "retain"] as const;
export type MemorySource = (typeof MEMORY_SOURCES)[number];

/** What the Memory page asks for: a search text (empty: list newest first), the sources kept (none: all) and a lower time bound in epoch seconds. */
export type MemoryParams = {
  readonly q: string;
  readonly sources: readonly MemorySource[];
  readonly since: number | null;
};

const readMemory = sdkQuery(getApiMemory, getApiMemoryQueryKey);

/** The workspace's memory rows for `params`: one read per distinct search and filter. */
export function memoryQuery(project: string, params: MemoryParams) {
  return queryOptions(
    readMemory({
      query: {
        project,
        ...(params.q === "" ? {} : { q: params.q }),
        ...(params.sources.length === 0 ? {} : { source: params.sources.join(",") }),
        ...(params.since === null ? {} : { since: params.since }),
      },
    }),
  );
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
