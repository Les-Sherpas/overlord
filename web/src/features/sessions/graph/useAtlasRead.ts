import { getApiTasksAtlas } from "@overlord/api/client/sdk.gen";
import type { AtlasResponse, Snapshot } from "@overlord/api/client/types.gen";
import { platform } from "@overlord/api/platform";
import { snapshotQuery } from "@overlord/api/snapshot";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useEffect, useId, useMemo, useState, useSyncExternalStore } from "react";

const DEFAULT_SNAPSHOT_INTERVAL_MS = 3_000;
const MAX_TIMEOUT_MS = 2_147_483_647;
const UNAVAILABLE = { kind: "unavailable" } as const;

class AtlasRetryable extends Error {
  constructor(readonly receipt: number) {
    super("A fresh Atlas sample is unavailable");
  }
}

type AtlasRead = {
  readonly result: AtlasResponse | typeof UNAVAILABLE;
  readonly receipt: number;
  readonly ownerSnapshot?: Snapshot | undefined;
  readonly expiresAt?: number;
};

function useExpired(expiresAt: number | undefined): boolean {
  const [expiredAt, setExpiredAt] = useState<number>();
  useEffect(() => {
    if (expiresAt === undefined) return;
    let timer: number | undefined;
    const check = () => {
      const remaining = expiresAt - performance.now();
      if (remaining <= 0) setExpiredAt(expiresAt);
      else timer = window.setTimeout(check, Math.min(MAX_TIMEOUT_MS, Math.ceil(remaining)));
    };
    check();
    return () => window.clearTimeout(timer);
  }, [expiresAt]);
  return expiresAt !== undefined && expiresAt === expiredAt;
}

/** Follow accepted owner reads (the existing change stream), not another poll. */
export function useAtlasRead(project: string, owner: string) {
  const client = useQueryClient();
  const { visibility } = platform();
  const mount = useId();
  // gcTime: 0 still removes asynchronously; a same-tick remount must start empty.
  const queryKey = useMemo(() => ["task-atlas", owner, project, mount], [owner, project, mount]);
  const ownerKey = snapshotQuery(project).queryKey;
  const ownerRead = () => client.getQueryState<Snapshot>(ownerKey);
  const receipt = useSyncExternalStore(
    (changed) => client.getQueryCache().subscribe(changed),
    () => ownerRead()?.dataUpdateCount ?? 0,
  );
  const query = useQuery({
    enabled: () => !visibility.isHidden(),
    gcTime: 0,
    queryKey,
    refetchOnReconnect: false,
    refetchOnWindowFocus: false,
    retry: false,
    // A shell resync refreshes the owner snapshot; let its receipt drive Atlas, not both events.
    staleTime: "static",
    structuralSharing: false,
    queryFn: async ({ signal }): Promise<AtlasRead> => {
      const sample = ownerRead();
      const receipt = sample?.dataUpdateCount ?? 0;
      const ownerSnapshot = sample?.data;
      const deadline = AbortSignal.timeout(10_000);
      const { data, error, request, response } = await getApiTasksAtlas({
        query: { project },
        signal: AbortSignal.any([signal, deadline]),
      });
      signal.throwIfAborted();
      const status = response?.status;
      // Refusal headers are authoritative even if the body read failed or timed out.
      if (status !== undefined && status >= 400 && status < 500)
        return { receipt, result: UNAVAILABLE };
      if (
        status === 503 ||
        (request !== undefined && error instanceof TypeError) ||
        (deadline.aborted && error === deadline.reason) ||
        (error instanceof DOMException &&
          (error.name === "TimeoutError" || (deadline.aborted && error.name === "AbortError")))
      ) {
        throw new AtlasRetryable(receipt);
      }
      // Bad scope or unsupported wire shape replaces the old sample, not a stale fallback.
      if (data?.workspace !== project) return { receipt, result: UNAVAILABLE };
      // The change stream checks at the scoped panel interval, rounded up to whole seconds.
      const interval = ownerSnapshot?.interval ?? DEFAULT_SNAPSHOT_INTERVAL_MS;
      const expiresAt = performance.now() + 2_000 * Math.max(1, Math.ceil(interval / 1_000));
      return { ownerSnapshot, receipt, result: data, expiresAt };
    },
  });
  const retryable = query.error instanceof AtlasRetryable ? query.error : undefined;
  const lastAttempt = retryable?.receipt ?? query.data?.receipt;
  const { fetchStatus, refetch } = query;
  useEffect(() => {
    let wasHidden = false;
    const onVisibility = () => {
      const hidden = visibility.isHidden();
      if (hidden) void client.cancelQueries({ queryKey, exact: true });
      else if (wasHidden) void refetch({ cancelRefetch: false });
      wasHidden = hidden;
    };
    const unsubscribe = visibility.subscribe(onVisibility);
    onVisibility();
    return unsubscribe;
  }, [client, queryKey, refetch, visibility]);
  useEffect(() => {
    if (
      !visibility.isHidden() &&
      fetchStatus === "idle" &&
      lastAttempt !== undefined &&
      lastAttempt !== receipt
    ) {
      void refetch({ cancelRefetch: false });
    }
  }, [fetchStatus, lastAttempt, receipt, refetch, visibility]);
  const expiresAt = query.data?.expiresAt;
  const expired = useExpired(expiresAt);
  const stale = expired || (expiresAt !== undefined && retryable !== undefined);
  return {
    result: query.data?.result ?? (retryable === undefined ? undefined : UNAVAILABLE),
    stale,
    loading: query.isPending,
    ownerSnapshot:
      !stale && query.error === null && query.data?.receipt === receipt
        ? query.data.ownerSnapshot
        : undefined,
    retry: () => (visibility.isHidden() ? undefined : refetch({ cancelRefetch: false })),
  };
}
