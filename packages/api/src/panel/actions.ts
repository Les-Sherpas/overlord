import { useMutation, useQueryClient } from "@tanstack/react-query";
import { snapshotQuery } from "../snapshot";
import { todosKey } from "../todos";

/** What a panel action needs from the wire: the call that does it (it throws on a refusal). */
export type PanelRun = { readonly run: () => Promise<unknown> };

/** How the caller follows one action: `onMutate` returns the context the other two receive (a toast's id). */
export type PanelActionCallbacks<A extends PanelRun, C> = {
  readonly onMutate: (action: A) => C;
  readonly onError: (error: Error, action: A, context: C | undefined) => void;
  readonly onSuccess: (action: A, context: C) => void;
};

/**
 * Every panel action goes through here: `run` called, then the snapshot and the todos refetched once it settles, so
 * the page shows what the action changed without waiting for the next poll. Returns the mutation's `mutate`.
 */
export function usePanelActionMutation<A extends PanelRun, C>(
  project: string,
  callbacks: PanelActionCallbacks<A, C>,
): (action: A) => void {
  const queryClient = useQueryClient();
  const mutation = useMutation<unknown, Error, A, C>({
    mutationFn: (a: A) => a.run(),
    onError: (error, a, context) => callbacks.onError(error, a, context),
    onMutate: (a) => callbacks.onMutate(a),
    onSettled: () =>
      Promise.all([
        queryClient.invalidateQueries({ queryKey: snapshotQuery(project).queryKey }),
        queryClient.invalidateQueries({ queryKey: todosKey(project) }),
      ]),
    onSuccess: (_data, a, context) => callbacks.onSuccess(a, context),
  });
  return mutation.mutate;
}
