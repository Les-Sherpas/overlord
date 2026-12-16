import { type QueryClient, useMutation, useQueryClient } from "@tanstack/react-query";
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

/** Every change answers the usage status read afresh: the bar and the list show it without waiting for the stream. */
function showFresh(queryClient: QueryClient, project: string, fresh: UsageStatus) {
  queryClient.setQueryData(usageStatusQuery(project).queryKey, fresh);
}

/** A read already under way predates the change: dropped, so it cannot land after the change's answer and undo it. */
function dropReadsUnderWay(queryClient: QueryClient, project: string) {
  return queryClient.cancelQueries({ queryKey: usageStatusQuery(project).queryKey });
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
  });
}

/**
 * Finishes the sign-in with the code Anthropic's page showed, `label` naming the new account. A first account turns a
 * hub with none into one that serves models: Mimic's card and the setup's preflight are read again.
 */
export function useFinishMimicSignIn(project: string) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async (body: { readonly code: string; readonly label?: string }) =>
      (await postApiMimicAccountsSignInFinish({ body, throwOnError: true })).data,
    onSuccess: async (fresh) => {
      showFresh(queryClient, project, fresh);
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: mimicQuery(project).queryKey }),
        queryClient.invalidateQueries({ queryKey: preflightQuery.queryKey }),
      ]);
    },
  });
}

/** Switches a Mimic account on or off. */
export function useSetMimicAccountEnabled(project: string) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async ({ id, enabled }: { readonly id: string; readonly enabled: boolean }) =>
      (await patchApiMimicAccountsById({ body: { enabled }, path: { id }, throwOnError: true }))
        .data,
    onSuccess: (fresh) => showFresh(queryClient, project, fresh),
  });
}

/** Renames a Mimic account. */
export function useRenameMimicAccount(project: string) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async ({ id, label }: { readonly id: string; readonly label: string }) =>
      (await patchApiMimicAccountsById({ body: { label }, path: { id }, throwOnError: true })).data,
    onMutate: () => dropReadsUnderWay(queryClient, project),
    onSuccess: (fresh) => showFresh(queryClient, project, fresh),
  });
}

/** Puts Mimic's accounts in a new order: every account's id once, as Mimic requires. */
export function useReorderMimicAccounts(project: string) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async (ids: readonly string[]) =>
      (await putApiMimicAccountsOrder({ body: { ids: [...ids] }, throwOnError: true })).data,
    onMutate: () => dropReadsUnderWay(queryClient, project),
    onSuccess: (fresh) => showFresh(queryClient, project, fresh),
  });
}

/** Removes a Mimic account and its credential. */
export function useRemoveMimicAccount(project: string) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async (id: string) =>
      (await deleteApiMimicAccountsById({ path: { id }, throwOnError: true })).data,
    onSuccess: (fresh) => showFresh(queryClient, project, fresh),
  });
}
