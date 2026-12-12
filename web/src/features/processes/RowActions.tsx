import type { ModelOverrideView, ProcessEntry } from "@overlord/api/client/types.gen";
import { LOAD_WORD, loadWhy } from "@overlord/core/processes/rows";
import { EllipsisIcon, PlayIcon, UnlinkIcon, XIcon } from "lucide-react";
import { useState } from "react";
import {
  AlertDialog,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "@/components/ui/alert-dialog";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuGroup,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";

/** What a row's actions do to its process; each is the page's own write. */
export type RowActionHandlers = {
  readonly force: (entry: ProcessEntry) => void;
  readonly untrack: (entry: ProcessEntry) => void;
  readonly cancel: (entry: ProcessEntry) => void;
};

/** The two actions that ask before they act: running over the budget, and killing. */
type Asked = "force" | "cancel";

/**
 * A process row's actions, named by what they do. Force run (a queued process only) is a button on a desk. Stop tracking
 * frees a slot without killing, and Kill process (Stop service for a service) ends it: both sit in one Actions menu at
 * every width, so a row looks the same on a phone and at a desk. Force run and the kill ask in a dialog that names the
 * command, and the dialog's button repeats the menu's name for the same act. The menu's label says what the table only
 * says on hover or at a wide screen, so a touch screen reaches it too: the full command, where it runs, its ticket, why
 * it has its load, and why the session that asked is on the provider fallback.
 */
export function RowActions({
  entry,
  actions,
  fallback,
}: {
  readonly entry: ProcessEntry;
  readonly actions: RowActionHandlers;
  /** The fallback the session that asked is on right now, if any. */
  readonly fallback?: ModelOverrideView | undefined;
}) {
  const [asking, setAsking] = useState<Asked | null>(null);
  const queued = !entry.running && !entry.service;
  // A service holds no slot, so there is nothing to untrack.
  const untrackable = !entry.service;
  const killName = entry.service ? "Stop service" : "Kill process";
  return (
    <>
      <span className="inline-flex items-center justify-end gap-1">
        {queued ? (
          <Button
            aria-label={`Force run ${entry.command}`}
            className="max-sm:hidden"
            onClick={() => setAsking("force")}
            size="xs"
            variant="outline"
          >
            <PlayIcon data-icon="inline-start" />
            Force run
          </Button>
        ) : null}
        <DropdownMenu>
          <DropdownMenuTrigger
            render={
              <Button aria-label={`Actions for ${entry.command}`} size="icon-xs" variant="ghost" />
            }
          >
            <EllipsisIcon />
          </DropdownMenuTrigger>
          <DropdownMenuContent align="end" className="min-w-52 sm:max-w-96">
            <DropdownMenuGroup>
              <DropdownMenuLabel className="flex flex-col gap-0.5">
                <span className="font-mono break-all">{entry.command}</span>
                <span className="font-normal break-all">in {entry.cwd}</span>
                {entry.ticket === null ? null : (
                  <span className="font-normal [overflow-wrap:anywhere]">
                    {`Ticket ${entry.ticket.id === null ? "" : `${entry.ticket.id}: `}${entry.ticket.title}`}
                  </span>
                )}
                <span className="font-normal">
                  {entry.service
                    ? "Service: a long-lived process, exempt from the pool"
                    : `${LOAD_WORD[entry.load]} load: ${loadWhy(entry)}`}
                </span>
                {fallback === undefined ? null : (
                  <span className="font-normal">{`On fallback ${fallback.model}: ${fallback.reason}`}</span>
                )}
              </DropdownMenuLabel>
              {queued ? (
                <DropdownMenuItem className="sm:hidden" onClick={() => setAsking("force")}>
                  <PlayIcon /> Force run
                </DropdownMenuItem>
              ) : null}
              {untrackable ? (
                <DropdownMenuItem onClick={() => actions.untrack(entry)}>
                  <UnlinkIcon />
                  <span className="flex min-w-0 flex-col">
                    Stop tracking
                    <span className="text-xs font-normal text-muted-foreground">
                      Frees its slot; the process keeps running
                    </span>
                  </span>
                </DropdownMenuItem>
              ) : null}
              <DropdownMenuItem onClick={() => setAsking("cancel")} variant="destructive">
                <XIcon /> {killName}
              </DropdownMenuItem>
            </DropdownMenuGroup>
          </DropdownMenuContent>
        </DropdownMenu>
      </span>
      <AlertDialog
        onOpenChange={(open) => (open ? undefined : setAsking(null))}
        open={asking !== null}
      >
        <AlertDialogContent>
          {asking === "force" ? (
            <AlertDialogHeader>
              <AlertDialogTitle>Run it now?</AlertDialogTitle>
              <AlertDialogDescription>
                Runs now, over the CPU/memory budget and ahead of the queue. Its load counts from
                then on, so what waits behind it waits for that room too.
              </AlertDialogDescription>
            </AlertDialogHeader>
          ) : (
            <AlertDialogHeader>
              <AlertDialogTitle>
                {entry.service ? "Stop the service?" : "Kill the process?"}
              </AlertDialogTitle>
              <AlertDialogDescription>
                <code className="break-all">{entry.command}</code>{" "}
                {entry.service
                  ? "is stopped now and stays stopped until something starts it again."
                  : "is killed now. Work it has not saved is lost, and the session that asked for it sees it fail."}
              </AlertDialogDescription>
            </AlertDialogHeader>
          )}
          <AlertDialogFooter>
            <AlertDialogCancel>Keep it</AlertDialogCancel>
            <Button
              onClick={() => {
                const was = asking;
                setAsking(null);
                if (was === "force") {
                  actions.force(entry);
                } else if (was === "cancel") {
                  actions.cancel(entry);
                }
              }}
              variant={asking === "cancel" ? "destructive" : "default"}
            >
              {asking === "force" ? "Force run" : killName}
            </Button>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </>
  );
}
