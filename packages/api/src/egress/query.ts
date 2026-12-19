import { queryOptions, useMutation, useQueryClient } from "@tanstack/react-query";
import { deleteApiEgressSecrets, getApiEgress, putApiEgressHosts } from "../client/sdk.gen";
import type { EgressAccess, EgressHost, EgressSecret } from "../client/types.gen";

export type { EgressAccess, EgressHost, EgressSecret };

/** What a lens or plugin (`owner`: `lens:<id>` or `plugin:<id>`) of workspace `project` reached outside, and holds. */
export const egressKey = (project: string, owner: string) => ["egress", project, owner] as const;

/** `GET /api/egress`: the hosts `owner` called and the secrets it uses or waits to use. */
export const egressAccessQuery = (project: string, owner: string) =>
  queryOptions({
    queryFn: async ({ signal }) =>
      (await getApiEgress({ query: { owner, project }, signal, throwOnError: true })).data,
    queryKey: egressKey(project, owner),
  });

/** `PUT /api/egress/hosts`: the user revokes `host` for `owner` (calls to it are refused) or allows it again. */
export function useRevokeEgressHost(project: string, owner: string) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async (change: { readonly host: string; readonly revoked: boolean }) =>
      (
        await putApiEgressHosts({
          body: { revoked: change.revoked },
          query: { host: change.host, owner, project },
          throwOnError: true,
        })
      ).data,
    onSuccess: () => queryClient.invalidateQueries({ queryKey: egressKey(project, owner) }),
  });
}

/** `DELETE /api/egress/secrets`: `owner` loses `ref` for `host`; its next use asks the user again. */
export function useForgetEgressSecret(project: string, owner: string) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async (secret: { readonly ref: string; readonly host: string }) =>
      (
        await deleteApiEgressSecrets({
          query: { host: secret.host, owner, project, ref: secret.ref },
          throwOnError: true,
        })
      ).data,
    onSuccess: () => queryClient.invalidateQueries({ queryKey: egressKey(project, owner) }),
  });
}
