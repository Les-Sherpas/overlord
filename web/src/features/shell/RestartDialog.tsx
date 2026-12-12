/**
 * The restart confirmation: what restarting overlordd does, Cancel (focused first, so Enter never restarts), and the
 * Restart button. Once overlordd took it, the dialog stays open and says "Restarting…" while it polls for the new
 * overlordd; it cannot be dismissed then. No new overlordd within the timeout shows an error and a way to keep waiting.
 */

import { type RestartTiming, useRestartDialog } from "@overlord/core/restart/restart";
import { useRef } from "react";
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
            {phase.kind === "lost" ? "overlord did not come back" : "Restart overlord?"}
          </AlertDialogTitle>
          <AlertDialogDescription>
            {phase.kind === "lost"
              ? "No new overlordd answered within 90 seconds. It may still be starting; check logs/daemon.log under the state directory."
              : "overlordd stops and starts again. This panel disconnects for a few seconds and reconnects by itself. Every session stops and resumes on its stored launch spec and session file: a turn that was running continues where it stopped, and a tool call it was making is cut, so the session is told to check what it did. Commands started with run_process keep running; jobs a worker held run again."}
          </AlertDialogDescription>
        </AlertDialogHeader>
        {problem === null ? null : (
          <p className="text-destructive text-sm" role="alert">
            {problem}
          </p>
        )}
        <AlertDialogFooter>
          {phase.kind === "lost" ? (
            <>
              <AlertDialogCancel ref={cancel}>Close</AlertDialogCancel>
              <Button onClick={dialog.keepWaiting}>Keep waiting</Button>
            </>
          ) : (
            <>
              <AlertDialogCancel disabled={waiting} ref={cancel}>
                Cancel
              </AlertDialogCancel>
              <AlertDialogAction
                disabled={!dialog.confirmable}
                onClick={() => void dialog.confirm()}
                variant="destructive"
              >
                {waiting ? (
                  <>
                    <Spinner aria-hidden="true" data-icon="inline-start" role="presentation" />
                    Restarting…
                  </>
                ) : (
                  "Restart overlord"
                )}
              </AlertDialogAction>
            </>
          )}
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  );
}
