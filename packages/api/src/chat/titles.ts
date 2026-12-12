import { keepPreviousData, queryOptions } from "@tanstack/react-query";
import { postApiSessionsByIdTitles } from "../client/sdk.gen";
import type { TitlesBody } from "../client/types.gen";

/** One message the navigator asks a title for: its role and its entry key. */
type TitleItem = TitlesBody["items"][number];

/** The root of a session's titles queries: the change stream's `titles:<session>` invalidates it. */
export function titlesKey(session: string, project: string) {
  return ["chat-titles", session, project] as const;
}

/**
 * `POST /sessions/{id}/titles` for `batch.items`: the model-written titles overlordd keeps for them. `batch.ids` names
 * the batch (one string, items joined) so each distinct batch is its own cache entry under `titlesKey`. Never refetched
 * on its own: a new batch is a new key, and the stream's `titles` topic invalidates the root when a batch of titles ended.
 */
export function titlesQuery(
  session: string,
  project: string,
  batch: { readonly items: readonly TitleItem[]; readonly ids: string },
  enabled: boolean,
) {
  return queryOptions({
    enabled,
    placeholderData: keepPreviousData,
    queryFn: async ({ signal }) =>
      (
        await postApiSessionsByIdTitles({
          body: { items: batch.items.map((r) => ({ key: r.key, role: r.role })) },
          path: { id: session },
          query: { project },
          signal,
          throwOnError: true,
        })
      ).data,
    queryKey: [...titlesKey(session, project), batch.ids],
    refetchOnWindowFocus: false,
    retry: false,
    staleTime: Number.POSITIVE_INFINITY,
  });
}
