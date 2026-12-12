import { type QueryClient, queryOptions, useQuery } from "@tanstack/react-query";
import { getApiRoleAccessQueryKey } from "../client/@tanstack/react-query.gen";
import { getApiRoleAccess } from "../client/sdk.gen";

/** How long the Role access read may take before the page says it could not be read and offers to try again. */
export const ROLE_ACCESS_TIMEOUT_MS = 10_000;

/**
 * The names a role's access may list (the servers of `mcp.json`, the skills of the agent dir) and each running session
 * of `project` with whether it runs the access its role has saved now. The read gives up after
 * {@link ROLE_ACCESS_TIMEOUT_MS}, saying so, and is not retried by itself: the page offers a retry.
 */
export function roleAccessQuery(project: string) {
  const options = { query: { project } };
  return queryOptions({
    queryFn: async ({ signal }) => {
      const timeout = AbortSignal.timeout(ROLE_ACCESS_TIMEOUT_MS);
      try {
        return (
          await getApiRoleAccess({
            ...options,
            signal: AbortSignal.any([signal, timeout]),
            throwOnError: true,
          })
        ).data;
      } catch (error) {
        if (timeout.aborted) {
          throw new Error(`Overlord did not answer within ${ROLE_ACCESS_TIMEOUT_MS / 1000} s.`);
        }
        throw error;
      }
    },
    queryKey: getApiRoleAccessQueryKey(options),
    retry: false,
  });
}

export function useRoleAccess(project: string) {
  return useQuery(roleAccessQuery(project));
}

/** Reads every workspace's Role access again: a setting, a server or a skill changed what it says. */
export function invalidateRoleAccess(queryClient: QueryClient): Promise<void> {
  return queryClient.invalidateQueries({ queryKey: [{ _id: "getApiRoleAccess" }] });
}
