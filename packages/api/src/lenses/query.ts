import { queryOptions, useMutation, useQueryClient } from "@tanstack/react-query";
import {
  deleteApiLensesById,
  getApiLenses,
  getApiLensesById,
  postApiLensesByIdAct,
} from "../client/sdk.gen";
import type {
  Lens,
  LensControl,
  Lenses,
  LensOption,
  LensPlacement,
  LensQuestion,
  LensScript,
  Question,
  QuestionState,
} from "../client/types.gen";

export type {
  Lens,
  LensControl,
  Lenses,
  LensOption,
  LensPlacement,
  LensQuestion,
  LensScript,
  Question,
  QuestionState,
};

/** What the user sets on a lens's controls: the inputs' values by control id, an option id, a boolean or a number. */
export type LensValues = Readonly<Record<string, string | number | boolean>>;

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

/** `GET /api/lenses/{id}`: one lens; null once it is removed (`404`), which a chat that drew it says, not a failure. */
export const lensQuery = (project: string, id: string) =>
  queryOptions({
    queryFn: async ({ signal }): Promise<Lens | null> => {
      const res = await getApiLensesById({ path: { id }, query: { project }, signal });
      if (res.response?.status === 404) {
        return null;
      }
      if (res.error !== undefined) {
        throw res.error;
      }
      return res.data ?? null;
    },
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

/** `POST /api/lenses/{id}/act`: the user presses button `action` with `values`; the lens's session hears it as one message. */
export function useActOnLens(project: string) {
  return useMutation({
    mutationFn: async ({
      id,
      action,
      values,
    }: {
      readonly id: string;
      readonly action: string;
      readonly values: LensValues;
    }) =>
      (
        await postApiLensesByIdAct({
          body: { action, values },
          path: { id },
          query: { project },
          throwOnError: true,
        })
      ).data,
  });
}
