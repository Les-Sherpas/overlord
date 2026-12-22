import { type QueryClient, queryOptions, useMutation, useQueryClient } from "@tanstack/react-query";
import { getApiDashboardLayout, putApiDashboardLayout } from "../client/sdk.gen";
import type { DashboardCell, DashboardLayout } from "../client/types.gen";

export type { DashboardCell, DashboardLayout };

type LayoutKey = readonly ["dashboard-layout", string];
const layoutKey = (project: string): LayoutKey => ["dashboard-layout", project];

/** A read started during a save must see the stored result, not replace the optimistic layout with old data. */
function waitForWrites(
  client: QueryClient,
  key: LayoutKey,
  signal: AbortSignal,
): Promise<void> | undefined {
  const pending = { exact: true, mutationKey: key };
  if (client.isMutating(pending) === 0) {
    return;
  }
  // The package targets ES2023, before Promise.withResolvers.
  return new Promise<void>((resolve, reject) => {
    const unsubscribe = client.getMutationCache().subscribe(({ type }) => {
      if (type === "updated" && client.isMutating(pending) === 0) {
        unsubscribe();
        signal.removeEventListener("abort", abort);
        resolve();
      }
    });
    function abort() {
      unsubscribe();
      reject(signal.reason);
    }
    signal.addEventListener("abort", abort, { once: true });
  });
}

/** `GET /api/dashboard/layout`: where the user put the workspace's dashboard cards, the same on every device. */
export const dashboardLayoutQuery = (project: string) =>
  queryOptions({
    queryFn: async ({ client, queryKey, signal }) => {
      const writes = waitForWrites(client, queryKey, signal);
      if (writes !== undefined) {
        await writes;
      }
      signal.throwIfAborted();
      return (await getApiDashboardLayout({ query: { project }, signal, throwOnError: true })).data;
    },
    queryKey: layoutKey(project),
  });

/** Show each edit immediately, but save complete layouts in submission order within the workspace. */
export function useWriteDashboardLayout(project: string) {
  const queryClient = useQueryClient();
  const key = layoutKey(project);
  const query = { exact: true, queryKey: key };
  return useMutation({
    mutationFn: async (cards: DashboardCell[]) =>
      (await putApiDashboardLayout({ body: { cards }, query: { project }, throwOnError: true }))
        .data,
    mutationKey: key,
    onError: () => {
      if (queryClient.isMutating({ exact: true, mutationKey: key }) === 1) {
        // The refetch waits for this mutation to settle; don't block settlement on the refetch.
        void queryClient.invalidateQueries(query);
      }
    },
    onMutate: (cards) => {
      // Cancel reverts in-flight reads synchronously. The next gesture can now read this edit.
      void queryClient.cancelQueries(query);
      queryClient.setQueryData<DashboardLayout>(key, { cards });
    },
    scope: { id: `${key[0]}:${project}` },
  });
}
