/**
 * The upgrade dialog: the installed release and the newest one, its release notes, Upgrade now, and Check now, which
 * asks GitHub for the newest release at once. An upgrade overlordd takes closes the dialog: the restart that follows is
 * the footer's to show. The status's own sentence says where upgrades come from; Upgrade now stays wherever an upgrade
 * job installs releases (an apt server's upgrade unit). A running or failed upgrade shows its job's log end.
 */

import type { UpgradeStatus } from "@overlord/api/client/types.gen";
import { useUpgradeDialog } from "@overlord/core/upgrade/dialog";
import { canUpgrade, checkedLine, summary } from "@overlord/core/upgrade/upgrade";
import { ErrorLine } from "@/components/ErrorLine";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Spinner } from "@/components/ui/spinner";
import { upgradeDialogText } from "./UpgradeDialog.i18n";

export function UpgradeDialog({
  status,
  open,
  onOpenChange,
}: {
  readonly status: UpgradeStatus;
  readonly open: boolean;
  readonly onOpenChange: (open: boolean) => void;
}) {
  const dialog = useUpgradeDialog(onOpenChange);
  const { busy, error } = dialog;
  const target = status.target;
  return (
    <Dialog onOpenChange={dialog.changeOpen} open={open}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>{upgradeDialogText("title")}</DialogTitle>
          <DialogDescription>{summary(status)}</DialogDescription>
        </DialogHeader>
        {status.notes_url === null || status.latest === null ? null : (
          <a
            className="justify-self-start text-sm underline underline-offset-4"
            href={status.notes_url}
            rel="noreferrer"
            target="_blank"
          >
            {upgradeDialogText("notes", { version: status.latest })}
          </a>
        )}
        <div className="flex items-center gap-2 text-sm">
          <Button
            className="ml-auto"
            disabled={busy || status.state === "running"}
            onClick={dialog.checkNow}
            variant="outline"
          >
            {dialog.checking ? (
              <>
                <Spinner aria-hidden="true" data-icon="inline-start" role="presentation" />
                {upgradeDialogText("checking")}
              </>
            ) : (
              upgradeDialogText("checkNow")
            )}
          </Button>
        </div>
        <p className="text-muted-foreground text-xs">
          {upgradeDialogText("checkedLine", {
            checked: checkedLine(status),
            host: status.host_says,
          })}
        </p>
        {status.log_tail === null ? null : (
          <pre
            aria-label={upgradeDialogText("log")}
            role="log"
            className="max-h-48 overflow-auto whitespace-pre-wrap break-all rounded-md bg-muted p-2 font-mono text-muted-foreground text-xs"
          >
            {status.log_tail}
          </pre>
        )}
        {error === null ? null : <ErrorLine>{error}</ErrorLine>}
        {target === null || !canUpgrade(status) ? null : (
          <DialogFooter>
            <Button disabled={busy} onClick={() => dialog.upgradeNow(target)}>
              {upgradeDialogText("upgradeNow")}
            </Button>
          </DialogFooter>
        )}
      </DialogContent>
    </Dialog>
  );
}
