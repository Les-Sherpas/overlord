import { queryOptions, useMutation, useQueryClient } from "@tanstack/react-query";
import { deleteApiLensesById, getApiLenses, getApiLensesById } from "../client/sdk.gen";
import type { Lens, Lenses, LensPlacement, LensScript } from "../client/types.gen";

export type { Lens, Lenses, LensPlacement, LensScript };

/** Every lens read of workspace `project`: what the `lenses` topic makes stale. */
export const lensesKey = (project: string) => ["lenses", project] as const;

/** `GET /api/lenses`: the workspace's lenses, oldest first, only `placement`'s and `session`'s when given. */
export const lensesQuery = (
  project: string,
  filter: { readonly placement?: LensPlacement; readonly session?: string } = {},
) =>
  queryOptions({
    queryFn: async () =>
      (
        await getApiLenses({
          query: {
            project,
            ...(filter.placement === undefined ? {} : { placement: filter.placement }),
            ...(filter.session === undefined ? {} : { session: filter.session }),
          },
          throwOnError: true,
        })
      ).data,
    queryKey: [
      ...lensesKey(project),
      "list",
      filter.placement ?? null,
      filter.session ?? null,
    ] as const,
  });

/** `GET /api/lenses/{id}`: one lens. */
export const lensQuery = (project: string, id: string) =>
  queryOptions({
    queryFn: async () =>
      (await getApiLensesById({ path: { id }, query: { project }, throwOnError: true })).data,
    queryKey: [...lensesKey(project), "lens", id] as const,
  });

/** `DELETE /api/lenses/{id}`: the user takes a lens away; the lenses are read again either way. */
export function useRemoveLens(project: string) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async (id: string) =>
      (await deleteApiLensesById({ path: { id }, query: { project }, throwOnError: true })).data,
    onSettled: () => queryClient.invalidateQueries({ queryKey: lensesKey(project) }),
  });
}
