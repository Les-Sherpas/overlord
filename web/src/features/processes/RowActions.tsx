import type { ModelOverrideView, ProcessEntry } from "@overlord/api/client/types.gen";
import { NO_VOCAB } from "@overlord/api/vocab";
import { fallbackWhy, LOAD_WORD, loadWhy } from "@overlord/core/processes/rows";
import { word } from "@overlord/core/vocab";
import {
  EllipsisIcon,
  ListTodoIcon,
  MessageSquareIcon,
  PlayIcon,
  UnlinkIcon,
  XIcon,
} from "lucide-react";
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
import type { InAppLink } from "@/lib/links";

/** What a row's actions do to its process; each is the page's own write. */
export type RowActionHandlers = {
  readonly force: (entry: ProcessEntry) => void;
  readonly untrack: (entry: ProcessEntry) => void;
  readonly cancel: (entry: ProcessEntry) => void;
};

/** The actions that ask before they act: running over the budget, freeing a slot, and ending the entry. */
type Asked = "force" | "untrack" | "cancel";

/** The ticket as one line: `BF: Port the queue`, its id first when it has one. */
function ticketLine(ticket: NonNullable<ProcessEntry["ticket"]>): string {
  return `${ticket.id === null ? "" : `${ticket.id}: `}${ticket.title}`;
}

/**
 * A process row's actions, named by what they do. Force run (a queued process only) is a button on a desk. Stop counting
 * (a running process only) frees its slot without killing it. The end of an entry depends on where it is: a queued one
 * never started, so it is only Removed from queue; a running one is killed (Stop service for a service). All sit in one
 * Actions menu at every width, so a row looks the same on a phone and at a desk, with Open chat and Open task first
 * when the row leads to them. Force run, Stop counting and the end ask in a dialog that names the command, and the
 * dialog's button repeats the menu's name for the same act. The menu's label says what the table only says on hover or
 * at a wide screen, so a touch screen reaches it too: the full command, where it runs, its ticket (when no Open task
 * leads to it), why it has its load, and why the session that asked is on the provider fallback.
 */
export function RowActions({
  entry,
  actions,
  fallback,
  chat = null,
  task = null,
}: {
  readonly entry: ProcessEntry;
  readonly actions: RowActionHandlers;
  /** The fallback the session that asked is on right now, if any. */
  readonly fallback?: ModelOverrideView | undefined;
  /** The session's chat, when the row leads to it. */
  readonly chat?: InAppLink | null;
  /** The ticket's panel on the Tasks page, when the row leads to it. */
  readonly task?: InAppLink | null;
}) {
  const [asking, setAsking] = useState<Asked | null>(null);
  const queued = !entry.running && !entry.service;
  // A service holds no slot, a queued entry is admitted at once and uncounted by it (not what "stop counting" says), and
  // an uncounted one is already not counted: only a running counted process frees a slot.
  const untrackable = entry.running && !entry.service && entry.untrackedBy === null;
  const endName = queued ? "Remove from queue" : entry.service ? "Stop service" : "Kill process";
  const command = <code className="break-all">{entry.command}</code>;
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
                {entry.ticket === null || task !== null ? null : (
                  <span className="font-normal [overflow-wrap:anywhere]">
                    {word(NO_VOCAB, "ticket", { sentence: true })} {ticketLine(entry.ticket)}
                  </span>
                )}
                <span className="font-normal">
                  {entry.service
                    ? "Service: a long-lived process, exempt from the pool"
                    : `${LOAD_WORD[entry.load]} load: ${loadWhy(entry)}`}
                </span>
                {fallback === undefined ? null : (
                  <span className="font-normal">{fallbackWhy(fallback)}</span>
                )}
              </DropdownMenuLabel>
              {chat === null ? null : (
                <DropdownMenuItem
                  onClick={(event) => {
                    event.preventDefault();
                    chat.follow();
                  }}
                  render={<a href={chat.href} />}
                >
                  <MessageSquareIcon /> Open chat
                </DropdownMenuItem>
              )}
              {task === null || entry.ticket === null ? null : (
                <DropdownMenuItem
                  onClick={(event) => {
                    event.preventDefault();
                    task.follow();
                  }}
                  render={<a href={task.href} />}
                >
                  <ListTodoIcon />
                  <span className="flex min-w-0 flex-col">
                    Open {word(NO_VOCAB, "ticket")}
                    <span className="text-xs font-normal [overflow-wrap:anywhere] text-muted-foreground">
                      {ticketLine(entry.ticket)}
                    </span>
                  </span>
                </DropdownMenuItem>
              )}
              {queued ? (
                <DropdownMenuItem className="sm:hidden" onClick={() => setAsking("force")}>
                  <PlayIcon /> Force run
                </DropdownMenuItem>
              ) : null}
              {untrackable ? (
                <DropdownMenuItem onClick={() => setAsking("untrack")}>
                  <UnlinkIcon />
                  <span className="flex min-w-0 flex-col">
                    Stop counting
                    <span className="text-xs font-normal text-muted-foreground">
                      Frees its slot; the process keeps running
                    </span>
                  </span>
                </DropdownMenuItem>
              ) : null}
              <DropdownMenuItem onClick={() => setAsking("cancel")} variant="destructive">
                <XIcon /> {endName}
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
                {command} runs now, over the CPU/memory budget and ahead of the queue. Its load
                counts from then on, so what waits behind it waits for that room too.
              </AlertDialogDescription>
            </AlertDialogHeader>
          ) : asking === "untrack" ? (
            <AlertDialogHeader>
              <AlertDialogTitle>Stop counting it?</AlertDialogTitle>
              <AlertDialogDescription>
                {command} keeps running, but the queue no longer counts its load. Its slot is free,
                so the next build in line may start in it now, beside it.
              </AlertDialogDescription>
            </AlertDialogHeader>
          ) : (
            <AlertDialogHeader>
              <AlertDialogTitle>
                {queued
                  ? "Take it out of the queue?"
                  : entry.service
                    ? "Stop the service?"
                    : "Kill the process?"}
              </AlertDialogTitle>
              <AlertDialogDescription>
                {command}{" "}
                {queued
                  ? "never started. It leaves the queue, and the session that asked is told it was cancelled before it ran."
                  : entry.service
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
                } else if (was === "untrack") {
                  actions.untrack(entry);
                } else if (was === "cancel") {
                  actions.cancel(entry);
                }
              }}
              variant={asking === "cancel" ? "destructive" : "default"}
            >
              {asking === "force" ? "Force run" : asking === "untrack" ? "Stop counting" : endName}
            </Button>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </>
  );
}
