import { type MutationFunction, type QueryClient, useMutation } from "@tanstack/react-query";
import {
  deleteApiMimicAccountsById,
  patchApiMimicAccountsById,
  postApiMimicAccountsSignIn,
  postApiMimicAccountsSignInFinish,
  putApiMimicAccountsOrder,
} from "../client/sdk.gen";
import type { MimicSignIn, UsageStatus } from "../client/types.gen";
import { mimicQuery } from "../settings/mimic";
import { preflightQuery } from "../setup/query";
import { usageStatusQuery } from "./query";

// Mimic's pool and pending sign-in are shared across projects. Serialize the requests themselves as well as their
// cache writes: a later-arriving snapshot can be older, and two simultaneous renames can persist in either order.
const ACCOUNT_SCOPE = { id: "mimic-accounts" };

function useAccountChange<T>(
  project: string,
  mutationFn: MutationFunction<UsageStatus, T>,
  afterChange?: (client: QueryClient) => Promise<unknown>,
) {
  const { queryKey } = usageStatusQuery(project);
  const [{ query: _project, ...hostKey }] = queryKey;
  const reads = { queryKey: [hostKey] };
  return useMutation({
    mutationFn,
    onSuccess: async (fresh, _variables, _onMutateResult, { client }) => {
      // A stream refresh can start during the write. Cancel it before updating any workspace's copy of this
      // host-wide snapshot; cancellation may restore the pre-fetch value.
      await client.cancelQueries(reads);
      client.setQueriesData<UsageStatus>(reads, fresh);
      if (client.getQueryData(queryKey) === undefined) {
        client.setQueryData(queryKey, fresh);
      }
      await afterChange?.(client);
    },
    scope: ACCOUNT_SCOPE,
  });
}

/**
 * Starts adding a Mimic account: Anthropic's authorization page to open. `context` travels from `mutate` to the
 * callbacks (the tab opened in the click, for one).
 */
export function useStartMimicSignIn<C>(callbacks: {
  readonly onStarted: (started: MimicSignIn, context: C) => void;
  readonly onFailed: (error: unknown, context: C) => void;
}) {
  return useMutation({
    mutationFn: async (_context: C) =>
      (await postApiMimicAccountsSignIn({ throwOnError: true })).data,
    onError: (error, context) => callbacks.onFailed(error, context),
    onSuccess: (started, context) => callbacks.onStarted(started, context),
    scope: ACCOUNT_SCOPE,
  });
}

/**
 * Finishes the sign-in with the code Anthropic's page showed, `label` naming the new account. A first account turns a
 * hub with none into one that serves models: Mimic's card and the setup's preflight are read again.
 */
export function useFinishMimicSignIn(project: string) {
  return useAccountChange(
    project,
    async (body: { readonly code: string; readonly label?: string }) =>
      (await postApiMimicAccountsSignInFinish({ body, throwOnError: true })).data,
    (client) =>
      Promise.all([
        client.invalidateQueries({ queryKey: mimicQuery(project).queryKey }),
        client.invalidateQueries({ queryKey: preflightQuery.queryKey }),
      ]),
  );
}

/** Switches a Mimic account on or off. */
export function useSetMimicAccountEnabled(project: string) {
  return useAccountChange(
    project,
    async ({ id, enabled }: { readonly id: string; readonly enabled: boolean }) =>
      (await patchApiMimicAccountsById({ body: { enabled }, path: { id }, throwOnError: true }))
        .data,
  );
}

/** Renames a Mimic account. */
export function useRenameMimicAccount(project: string) {
  return useAccountChange(
    project,
    async ({ id, label }: { readonly id: string; readonly label: string }) =>
      (await patchApiMimicAccountsById({ body: { label }, path: { id }, throwOnError: true })).data,
  );
}

/** Puts Mimic's accounts in a new order: every account's id once, as Mimic requires. */
export function useReorderMimicAccounts(project: string) {
  const { queryKey } = usageStatusQuery(project);
  return useAccountChange(project, async (requested: readonly string[], { client }) => {
    // An add or removal ahead of this queued reorder may have changed membership. Keep the requested relative
    // order of survivors and append the new accounts in Mimic's order, just as the panel does during the move.
    const accounts = client.getQueryData(queryKey)?.status?.accounts;
    let ids: string[];
    if (accounts === undefined) {
      ids = [...requested];
    } else {
      const remaining = new Set(accounts.map(({ id }) => id));
      ids = requested.filter((id) => remaining.delete(id));
      for (const id of remaining) {
        ids.push(id);
      }
    }
    return (await putApiMimicAccountsOrder({ body: { ids }, throwOnError: true })).data;
  });
}

/** Removes a Mimic account and its credential. */
export function useRemoveMimicAccount(project: string) {
  return useAccountChange(
    project,
    async (id: string) =>
      (await deleteApiMimicAccountsById({ path: { id }, throwOnError: true })).data,
  );
}
