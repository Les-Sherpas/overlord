/**
 * The restart confirmation: what restarting overlordd does, Cancel (focused first, so Enter never restarts), and the
 * Restart button. Once overlordd took it, the dialog stays open and says "Restarting…" while it polls for the new
 * overlordd; it cannot be dismissed then. No new overlordd within the timeout shows an error and a way to keep waiting.
 */

import { type RestartTiming, useRestartDialog } from "@overlord/core/restart/restart";
import { useRef } from "react";
import { ErrorLine } from "@/components/ErrorLine";
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "@/components/ui/alert-dialog";
import { Button } from "@/components/ui/button";
import { Spinner } from "@/components/ui/spinner";
import { shellText } from "./shell.i18n";

export function RestartDialog({
  open,
  onOpenChange,
  timing,
}: {
  readonly open: boolean;
  readonly onOpenChange: (open: boolean) => void;
  /** Tests shorten the poll and the timeout. */
  readonly timing?: RestartTiming;
}) {
  const cancel = useRef<HTMLButtonElement>(null);
  const dialog = useRestartDialog(open, onOpenChange, timing);
  const { phase } = dialog;
  const waiting = phase.kind === "sending" || phase.kind === "restarting";
  const problem = dialog.refusal ?? dialog.error;
  return (
    <AlertDialog onOpenChange={dialog.changeOpen} open={open}>
      <AlertDialogContent initialFocus={cancel}>
        <AlertDialogHeader>
          <AlertDialogTitle>
            {shellText(phase.kind === "lost" ? "restartLost" : "restartTitle")}
          </AlertDialogTitle>
          <AlertDialogDescription>
            {shellText(phase.kind === "lost" ? "restartLostBody" : "restartBody")}
          </AlertDialogDescription>
        </AlertDialogHeader>
        {problem === null ? null : <ErrorLine>{problem}</ErrorLine>}
        <AlertDialogFooter>
          {phase.kind === "lost" ? (
            <>
              <AlertDialogCancel ref={cancel}>{shellText("close")}</AlertDialogCancel>
              <Button onClick={dialog.keepWaiting}>{shellText("keepWaiting")}</Button>
            </>
          ) : (
            <>
              <AlertDialogCancel disabled={waiting} ref={cancel}>
                {shellText("cancel")}
              </AlertDialogCancel>
              <AlertDialogAction
                disabled={!dialog.confirmable}
                onClick={() => void dialog.confirm()}
                variant="destructive"
              >
                {waiting ? (
                  <>
                    <Spinner aria-hidden="true" data-icon="inline-start" role="presentation" />
                    {shellText("restarting")}
                  </>
                ) : (
                  shellText("restart")
                )}
              </AlertDialogAction>
            </>
          )}
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  );
}
