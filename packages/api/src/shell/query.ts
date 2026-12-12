import { queryOptions } from "@tanstack/react-query";
import {
  getApiSessionsQueryKey,
  getApiWorkspacesQueryKey,
} from "../client/@tanstack/react-query.gen";
import { getApiSessions, getApiWorkspaces } from "../client/sdk.gen";
import { sdkQuery } from "../query";
import { LOADER_FRESH_MS } from "../snapshot";

const readSessions = sdkQuery(getApiSessions, getApiSessionsQueryKey);

/** The workspace's sessions with their profile, whether each is the main one, runs and works; the change stream's `sessions` topic makes it stale. */
export function sessionsQuery(project: string) {
  return queryOptions({ ...readSessions({ query: { project } }), staleTime: LOADER_FRESH_MS });
}

/** Every workspace overlordd records. */
export const workspacesQuery = sdkQuery(getApiWorkspaces, getApiWorkspacesQueryKey)();
