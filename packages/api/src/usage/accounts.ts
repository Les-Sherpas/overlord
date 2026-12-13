import { type QueryClient, useMutation, useQueryClient } from "@tanstack/react-query";
import {
  deleteApiMimicAccountsById,
  patchApiMimicAccountsById,
  postApiMimicAccountsSignIn,
  postApiMimicAccountsSignInFinish,
} from "../client/sdk.gen";
import type { MimicSignIn, UsageStatus } from "../client/types.gen";
import { usageStatusQuery } from "./query";

/** Every change answers the usage status read afresh: the bar and the list show it without waiting for the stream. */
function showFresh(queryClient: QueryClient, project: string, fresh: UsageStatus) {
  queryClient.setQueryData(usageStatusQuery(project).queryKey, fresh);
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

/** Finishes the sign-in with the code Anthropic's page showed, `label` naming the new account. */
export function useFinishMimicSignIn(project: string) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async (body: { readonly code: string; readonly label?: string }) =>
      (await postApiMimicAccountsSignInFinish({ body, throwOnError: true })).data,
    onSuccess: (fresh) => showFresh(queryClient, project, fresh),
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

/** Removes a Mimic account and its credential. */
export function useRemoveMimicAccount(project: string) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async (id: string) =>
      (await deleteApiMimicAccountsById({ path: { id }, throwOnError: true })).data,
    onSuccess: (fresh) => showFresh(queryClient, project, fresh),
  });
}
