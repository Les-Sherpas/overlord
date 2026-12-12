import type { UpgradeStatus } from "@overlord/api/client/types.gen";
import { messageOf } from "@overlord/api/errors";
import { useUpgradeActions } from "@overlord/api/upgrade/writes";
import { useState } from "react";

/**
 * The upgrade dialog's actions and the refusal of the last one. A refusal belongs to the attempt that drew it:
 * `changeOpen` forgets it as the dialog closes, so reopening starts clean. An upgrade overlordd takes closes the dialog:
 * the restart that follows is the footer's to show.
 */
export function useUpgradeDialog(status: UpgradeStatus, onOpenChange: (open: boolean) => void) {
  const [error, setError] = useState<string | null>(null);
  const actions = useUpgradeActions(status.workspace, {
    onFailed: (e) => setError(messageOf(e)),
    onMutate: () => setError(null),
    onStarted: () => onOpenChange(false),
  });
  const { cancel, check, setAuto, start } = actions;
  return {
    busy: cancel.isPending || check.isPending || setAuto.isPending || start.isPending,
    cancelCountdown: () => cancel.mutate(),
    changeOpen: (next: boolean) => {
      if (!next) {
        setError(null);
      }
      onOpenChange(next);
    },
    checkNow: () => check.mutate(),
    checking: check.isPending,
    error,
    setAuto: (on: boolean) => setAuto.mutate(on),
    upgradeNow: (target: string) => start.mutate(target),
  };
}
