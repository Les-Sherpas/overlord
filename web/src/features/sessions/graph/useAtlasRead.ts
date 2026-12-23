import { getApiTasksAtlas } from "@overlord/api/client/sdk.gen";
import type { AtlasResponse, Snapshot } from "@overlord/api/client/types.gen";
import { snapshotQuery } from "@overlord/api/snapshot";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useEffect, useSyncExternalStore } from "react";

class AtlasRetryable extends Error {
  constructor(readonly receipt: number) {
    super("A fresh Atlas sample is unavailable");
  }
}

type AtlasRead = {
  readonly result: AtlasResponse | { readonly kind: "unavailable" };
  readonly receipt: number;
  readonly ownerSnapshot: Snapshot | undefined;
};

/** Follow accepted owner reads (the existing change stream), not another poll. */
export function useAtlasRead(project: string, owner: string) {
  const client = useQueryClient();
  const ownerKey = snapshotQuery(project).queryKey;
  const ownerRead = () => client.getQueryState<Snapshot>(ownerKey);
  const receipt = useSyncExternalStore(
    (changed) => client.getQueryCache().subscribe(changed),
    () => ownerRead()?.dataUpdateCount ?? 0,
  );
  const query = useQuery({
    gcTime: 0,
    queryKey: ["task-atlas", owner, project],
    refetchOnWindowFocus: "always",
    retry: false,
    structuralSharing: false,
    queryFn: async ({ signal }): Promise<AtlasRead> => {
      const sample = ownerRead();
      const receipt = sample?.dataUpdateCount ?? 0;
      const ownerSnapshot = sample?.data;
      const deadline = AbortSignal.timeout(10_000);
      const unavailable = {
        ownerSnapshot: undefined,
        receipt,
        result: { kind: "unavailable" },
      } as const;
      try {
        const { data, response } = await getApiTasksAtlas({
          query: { project },
          signal: AbortSignal.any([signal, deadline]),
        });
        if (deadline.aborted || response === undefined || response.status === 503) {
          if (signal.aborted) signal.throwIfAborted();
          throw new AtlasRetryable(receipt);
        }
        // Bad scope, old daemon, or refusal: replace the old sample, not a stale fallback.
        return data?.workspace === project ? { ownerSnapshot, receipt, result: data } : unavailable;
      } catch (error) {
        if (signal.aborted || error instanceof AtlasRetryable) throw error;
        if (deadline.aborted || error instanceof TypeError) throw new AtlasRetryable(receipt);
        // An unsupported wire shape is not a transient failure.
        return unavailable;
      }
    },
  });
  const lastAttempt =
    query.error instanceof AtlasRetryable ? query.error.receipt : query.data?.receipt;
  const { fetchStatus, refetch } = query;
  useEffect(() => {
    if (fetchStatus === "idle" && lastAttempt !== undefined && lastAttempt !== receipt)
      void refetch();
  }, [fetchStatus, lastAttempt, receipt, refetch]);
  return {
    result: query.data?.result,
    stale: query.error instanceof AtlasRetryable,
    loading: query.isPending,
    ownerSnapshot:
      query.error === null && query.data?.receipt === receipt
        ? query.data.ownerSnapshot
        : undefined,
    retry: refetch,
  };
}
