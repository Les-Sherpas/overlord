import { useMutation, useQueryClient } from "@tanstack/react-query";
import { postApiUpgrade, postApiUpgradeCheck } from "../client/sdk.gen";
import { upgradeQuery } from "./query";

/** Installing refreshes the status in the background; checking supplies the fresh status without installing it. */
export function useUpgradeActions() {
  const queryClient = useQueryClient();
  const start = useMutation({
    mutationFn: async (target: string) => {
      await postApiUpgrade({ body: { target }, throwOnError: true });
    },
    onSettled: () => {
      // Report the handoff or refusal without waiting for overlordd to answer again.
      void queryClient.invalidateQueries({ queryKey: upgradeQuery.queryKey });
    },
  });
  const check = useMutation({
    mutationFn: async () => (await postApiUpgradeCheck({ throwOnError: true })).data,
    onSuccess: async (fresh) => {
      // A stream refresh can still be carrying the status from before this check.
      await queryClient.cancelQueries({ exact: true, queryKey: upgradeQuery.queryKey });
      queryClient.setQueryData(upgradeQuery.queryKey, fresh);
    },
  });
  return { check, start };
}
