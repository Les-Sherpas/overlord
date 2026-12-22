import { messageOf } from "@overlord/api/errors";
import { useUpgradeActions } from "@overlord/api/upgrade/writes";
import { useLayoutEffect } from "react";

/** Observe only the active dialog's latest action; detaching an observer does not cancel its request. */
export function useUpgradeDialog(open: boolean, onOpenChange: (open: boolean) => void) {
  const { check, start } = useUpgradeActions();
  const { reset: resetCheck } = check;
  const { reset: resetStart } = start;

  useLayoutEffect(() => {
    if (!open) {
      return undefined;
    }
    return () => {
      resetCheck();
      resetStart();
    };
  }, [open, resetCheck, resetStart]);

  return {
    busy: check.isPending || start.isPending,
    checkNow: () => {
      resetStart();
      check.mutate();
    },
    checking: check.isPending,
    error: check.isError ? messageOf(check.error) : start.isError ? messageOf(start.error) : null,
    upgradeNow: (target: string) => {
      resetCheck();
      // The footer shows the restart; only the currently observed handoff closes this dialog.
      start.mutate(target, { onSuccess: () => onOpenChange(false) });
    },
  };
}
