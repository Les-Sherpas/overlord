import { queryOptions, useMutation, useQueryClient } from "@tanstack/react-query";
import { getApiDashboardLayout, putApiDashboardLayout } from "../client/sdk.gen";
import type { DashboardCell, DashboardLayout } from "../client/types.gen";

export type { DashboardCell, DashboardLayout };

/** `GET /api/dashboard/layout`: where the user put the workspace's dashboard cards, the same on every device. */
export const dashboardLayoutQuery = (project: string) =>
  queryOptions({
    queryFn: async () =>
      (await getApiDashboardLayout({ query: { project }, throwOnError: true })).data,
    queryKey: ["dashboard-layout", project],
  });

/** Stores a layout: the page shows it at once, and the server's answer (or the old layout, on a refusal) follows. */
export function useWriteDashboardLayout(project: string) {
  const queryClient = useQueryClient();
  const key = dashboardLayoutQuery(project).queryKey;
  return useMutation({
    mutationFn: async (cards: DashboardCell[]) =>
      (await putApiDashboardLayout({ body: { cards }, query: { project }, throwOnError: true }))
        .data,
    onError: () => queryClient.invalidateQueries({ queryKey: key }),
    onMutate: (cards) => queryClient.setQueryData<DashboardLayout>(key, { cards }),
  });
}
