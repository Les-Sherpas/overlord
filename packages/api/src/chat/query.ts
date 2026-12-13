import { queryOptions } from "@tanstack/react-query";
import {
  getApiSessionsByIdCommandsQueryKey,
  getApiSessionsByIdFilesQueryKey,
  getApiSessionsByIdLastRequestQueryKey,
  getApiSessionsByIdModelsQueryKey,
  getApiSessionsByIdStatusQueryKey,
  getApiSessionsByIdThinkingQueryKey,
  getApiSessionsByIdTreeQueryKey,
} from "../client/@tanstack/react-query.gen";
import {
  getApiSessionsByIdCommands,
  getApiSessionsByIdFiles,
  getApiSessionsByIdLastRequest,
  getApiSessionsByIdModels,
  getApiSessionsByIdStatus,
  getApiSessionsByIdThinking,
  getApiSessionsByIdTree,
} from "../client/sdk.gen";
import type { SessionStatus } from "../client/types.gen";
import { sdkQuery } from "../query";
import { LOADER_FRESH_MS } from "../snapshot";

/**
 * The session's status; null when overlordd runs no child for it (`404`), which is "not running", not a failure. The
 * chat's writes invalidate it through `sessionStatusQuery(session, project).queryKey`.
 */
export function sessionStatusQuery(session: string, project: string) {
  const read = { path: { id: session }, query: { project } };
  return queryOptions({
    queryFn: async ({ signal }): Promise<SessionStatus | null> => {
      const res = await getApiSessionsByIdStatus({ ...read, signal });
      if (res.response?.status === 404) {
        return null;
      }
      if (res.error !== undefined) {
        throw res.error;
      }
      return res.data ?? null;
    },
    queryKey: getApiSessionsByIdStatusQueryKey(read),
    // The home's loader and the chat mounting after it share one read; the stream's `status:<session>` makes it stale.
    staleTime: LOADER_FRESH_MS,
  });
}

/** The files under the session's cwd matching the `@` mention's text. */
export const sessionFilesQuery = sdkQuery(getApiSessionsByIdFiles, getApiSessionsByIdFilesQueryKey);

/** The slash commands the session's agent offers. */
export const sessionCommandsQuery = sdkQuery(
  getApiSessionsByIdCommands,
  getApiSessionsByIdCommandsQueryKey,
);

/** The session's tree, for the tree dialog. */
export const sessionTreeQuery = sdkQuery(getApiSessionsByIdTree, getApiSessionsByIdTreeQueryKey);

/** The models the session may switch to, matching the picker's query. */
export const sessionModelsQuery = sdkQuery(
  getApiSessionsByIdModels,
  getApiSessionsByIdModelsQueryKey,
);

/** The request Mimic logged last for the session's conversation: what served it. Stale on `status:<session>`. */
export function sessionLastRequestQuery(session: string, project: string) {
  const read = { path: { id: session }, query: { project } };
  return queryOptions({
    queryFn: async ({ signal }) =>
      (await getApiSessionsByIdLastRequest({ ...read, signal, throwOnError: true })).data.request,
    queryKey: getApiSessionsByIdLastRequestQueryKey(read),
  });
}

/** The session's thinking level and the levels its model takes. */
export const sessionThinkingQuery = sdkQuery(
  getApiSessionsByIdThinking,
  getApiSessionsByIdThinkingQueryKey,
);
