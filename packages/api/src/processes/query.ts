import { queryOptions, useQueryClient } from "@tanstack/react-query";
import { getApiProcessesQueryKey } from "../client/@tanstack/react-query.gen";
import {
  getApiProcesses,
  postApiProcessesByIdCancel,
  postApiProcessesByIdForce,
  postApiProcessesByIdRemoveQueued,
  postApiProcessesByIdUntrack,
} from "../client/sdk.gen";
import type { ProcessEntry } from "../client/types.gen";
import { messageOf } from "../errors";
import { sdkQuery } from "../query";
import { LOADER_FRESH_MS } from "../snapshot";

const readProcesses = sdkQuery(getApiProcesses, getApiProcessesQueryKey);

/** This Mac's processing queue, one read for every surface that shows it; the change stream's `processes` topic re-reads it. */
export function processesQuery(project: string) {
  return queryOptions({
    ...readProcesses({ query: { project } }),
    // The route's loader and the page mounting after it share one read.
    staleTime: LOADER_FRESH_MS,
  });
}

/** What a verb on a queue entry tells its caller: it went through, or the reason it did not. */
export type EntryVerbCallbacks = {
  readonly onDone: (entry: ProcessEntry) => void;
  readonly onError: (reason: string) => void;
};

/**
 * One verb on an entry (`call`), reporting how it went to `callbacks`, then reading the queue again at once rather than
 * when the stream says so.
 */
function useEntryVerb(
  project: string,
  call: (options: Parameters<typeof postApiProcessesByIdCancel<true>>[0]) => Promise<unknown>,
  callbacks: EntryVerbCallbacks,
): (entry: ProcessEntry) => Promise<void> {
  const queryClient = useQueryClient();
  return async (entry) => {
    try {
      await call({ path: { id: entry.id }, query: { project }, throwOnError: true });
      callbacks.onDone(entry);
    } catch (thrown) {
      callbacks.onError(messageOf(thrown));
    }
    await queryClient.invalidateQueries({ queryKey: processesQuery(project).queryKey });
  };
}

/** Stop a service or kill a running entry. */
export function useCancelEntry(
  project: string,
  callbacks: EntryVerbCallbacks,
): (entry: ProcessEntry) => Promise<void> {
  return useEntryVerb(project, postApiProcessesByIdCancel, callbacks);
}

/** Remove an entry only if it is still queued; never stop it once it has started. */
export function useRemoveQueuedEntry(
  project: string,
  callbacks: EntryVerbCallbacks,
): (entry: ProcessEntry) => Promise<void> {
  return useEntryVerb(project, postApiProcessesByIdRemoveQueued, callbacks);
}

/** Run one waiting entry now, past the pool's pricing. */
export function useForceEntry(
  project: string,
  callbacks: EntryVerbCallbacks,
): (entry: ProcessEntry) => Promise<void> {
  return useEntryVerb(project, postApiProcessesByIdForce, callbacks);
}

/** Stop tracking one entry: free its slot without killing it. */
export function useUntrackEntry(
  project: string,
  callbacks: EntryVerbCallbacks,
): (entry: ProcessEntry) => Promise<void> {
  return useEntryVerb(project, postApiProcessesByIdUntrack, callbacks);
}
