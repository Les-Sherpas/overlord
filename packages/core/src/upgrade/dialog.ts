import { messageOf } from "@overlord/api/errors";
import { useUpgradeActions } from "@overlord/api/upgrade/writes";
import { useState } from "react";

/**
 * The upgrade dialog's actions and the refusal of the last one. A refusal belongs to the attempt that drew it:
 * `changeOpen` forgets it as the dialog closes, so reopening starts clean. An upgrade overlordd takes closes the dialog:
 * the restart that follows is the footer's to show.
 */
export function useUpgradeDialog(onOpenChange: (open: boolean) => void) {
  const [error, setError] = useState<string | null>(null);
  const actions = useUpgradeActions({
    onFailed: (e) => setError(messageOf(e)),
    onMutate: () => setError(null),
    onStarted: () => onOpenChange(false),
  });
  const { check, start } = actions;
  return {
    busy: check.isPending || start.isPending,
    changeOpen: (next: boolean) => {
      if (!next) {
        setError(null);
      }
      onOpenChange(next);
    },
    checkNow: () => check.mutate(),
    checking: check.isPending,
    error,
    upgradeNow: (target: string) => start.mutate(target),
  };
}
