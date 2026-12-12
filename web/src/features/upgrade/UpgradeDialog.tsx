/**
 * The upgrade dialog: the installed release and the newest one, its release notes, Upgrade now, Cancel countdown
 * while one counts down, the switch that opts in to automatic upgrades (`upgrade.auto` on the host's workspace), and
 * Check now, which asks GitHub for the newest release at once. An upgrade overlordd takes closes the dialog: the
 * restart that follows is the footer's to show. Where this app arms no countdown (apt on a server, the container image)
 * the status's own sentence replaces the switch and says where upgrades come from; Upgrade now stays wherever an upgrade
 * job installs releases (the Mac, an apt server's upgrade unit). A running or failed upgrade shows its job's log end.
 */

import type { UpgradeStatus } from "@overlord/api/client/types.gen";
import { useUpgradeDialog } from "@overlord/core/upgrade/dialog";
import { canUpgrade, checkedLine, summary } from "@overlord/core/upgrade/upgrade";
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
import { Switch } from "@/components/ui/switch";

export function UpgradeDialog({
  status,
  open,
  onOpenChange,
}: {
  readonly status: UpgradeStatus;
  readonly open: boolean;
  readonly onOpenChange: (open: boolean) => void;
}) {
  const dialog = useUpgradeDialog(status, onOpenChange);
  const { busy, error } = dialog;
  const target = status.target;
  return (
    <Dialog onOpenChange={dialog.changeOpen} open={open}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>Upgrade</DialogTitle>
          <DialogDescription>{summary(status)}</DialogDescription>
        </DialogHeader>
        {status.notes_url === null || status.latest === null ? null : (
          <a
            className="justify-self-start text-sm underline underline-offset-4"
            href={status.notes_url}
            rel="noreferrer"
            target="_blank"
          >
            Release notes for {status.latest}
          </a>
        )}
        <div className="flex items-center gap-2 text-sm">
          {status.host_managed === null ? (
            <>
              <Switch
                aria-label="Upgrade automatically"
                checked={status.auto}
                disabled={busy}
                onCheckedChange={dialog.setAuto}
              />
              <span>Upgrade automatically</span>
            </>
          ) : null}
          <Button
            className="ml-auto"
            disabled={busy || status.state === "running"}
            onClick={dialog.checkNow}
            variant="outline"
          >
            {dialog.checking ? (
              <>
                <Spinner aria-hidden="true" data-icon="inline-start" role="presentation" />
                Checking…
              </>
            ) : (
              "Check now"
            )}
          </Button>
        </div>
        <p className="text-muted-foreground text-xs">
          {checkedLine(status)} GitHub is asked every 6 hours.{" "}
          {status.host_managed ??
            "When on, an upgrade is announced 10 minutes before it starts. Upgrading restarts the app; sessions resume on their sessions."}
        </p>
        {status.log_tail === null ? null : (
          <pre
            aria-label="Upgrade log"
            role="log"
            className="max-h-48 overflow-auto whitespace-pre-wrap break-all rounded-md bg-muted p-2 font-mono text-muted-foreground text-xs"
          >
            {status.log_tail}
          </pre>
        )}
        {error === null ? null : (
          <p className="text-destructive text-sm" role="alert">
            {error}
          </p>
        )}
        {target === null || !canUpgrade(status) ? null : (
          <DialogFooter>
            {status.state === "armed" ? (
              <Button disabled={busy} onClick={dialog.cancelCountdown} variant="outline">
                Cancel countdown
              </Button>
            ) : null}
            <Button disabled={busy} onClick={() => dialog.upgradeNow(target)}>
              Upgrade now
            </Button>
          </DialogFooter>
        )}
      </DialogContent>
    </Dialog>
  );
}
