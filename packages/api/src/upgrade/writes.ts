import { useMutation, useQueryClient } from "@tanstack/react-query";
import {
  postApiUpgrade,
  postApiUpgradeCancel,
  postApiUpgradeCheck,
  putApiSettingsById,
} from "../client/sdk.gen";
import { invalidateSettings } from "../settings/query";
import { upgradeQuery } from "./query";

/**
 * What the upgrade dialog sends. The three that change something (`setAuto`, `cancel`, `start`) read the upgrade and the
 * host's settings again once they settle; `check` asks GitHub for the newest release and answers the fresh status, which
 * it never installs. `onMutate` runs before each, `onFailed` on a refusal, `onStarted` once overlordd took an upgrade.
 */
export function useUpgradeActions(
  workspace: string,
  callbacks: {
    readonly onMutate: () => void;
    readonly onFailed: (error: unknown) => void;
    readonly onStarted: () => void;
  },
) {
  const queryClient = useQueryClient();
  const settled = {
    onError: callbacks.onFailed,
    onMutate: callbacks.onMutate,
    onSettled: () =>
      Promise.all([
        queryClient.invalidateQueries({ queryKey: upgradeQuery.queryKey }),
        invalidateSettings(queryClient, workspace),
      ]),
  };
  const setAuto = useMutation({
    mutationFn: async (on: boolean) =>
      putApiSettingsById({
        body: { value: on ? "on" : "off" },
        path: { id: "upgrade.auto" },
        query: { project: workspace },
        throwOnError: true,
      }),
    ...settled,
  });
  const cancel = useMutation({
    mutationFn: async () => postApiUpgradeCancel({ throwOnError: true }),
    ...settled,
  });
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
  return { cancel, check, setAuto, start };
}
