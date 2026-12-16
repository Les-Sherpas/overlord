import { useMutation, useQueryClient } from "@tanstack/react-query";
import { postApiUpgrade, postApiUpgradeCheck } from "../client/sdk.gen";
import { upgradeQuery } from "./query";

/**
 * What the upgrade dialog sends. `start` reads the upgrade again once it settles; `check` asks GitHub for the newest release and answers the fresh status, which
 * it never installs. `onMutate` runs before each, `onFailed` on a refusal, `onStarted` once overlordd took an upgrade.
 */
export function useUpgradeActions(callbacks: {
  readonly onMutate: () => void;
  readonly onFailed: (error: unknown) => void;
  readonly onStarted: () => void;
}) {
  const queryClient = useQueryClient();
  const settled = {
    onError: callbacks.onFailed,
    onMutate: callbacks.onMutate,
    onSettled: () => queryClient.invalidateQueries({ queryKey: upgradeQuery.queryKey }),
  };
  const start = useMutation({
    mutationFn: async (target: string) => {
      await postApiUpgrade({ body: { target }, throwOnError: true });
      // overlordd took it: the restart shows in the footer, not in the dialog.
      callbacks.onStarted();
    },
    ...settled,
  });
  const check = useMutation({
    mutationFn: async () => (await postApiUpgradeCheck({ throwOnError: true })).data,
    onError: callbacks.onFailed,
    onMutate: callbacks.onMutate,
    onSuccess: (fresh) => queryClient.setQueryData(upgradeQuery.queryKey, fresh),
  });
  return { check, start };
}
