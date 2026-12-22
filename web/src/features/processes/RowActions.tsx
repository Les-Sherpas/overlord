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
import { Button } from "@/components/atoms/Button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuGroup,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuTrigger,
} from "@/components/atoms/DropdownMenu";
import { ConfirmDialog } from "@/components/organisms/ConfirmDialog";
import type { InAppLink } from "@/lib/links";

/** What a row's actions do to its process; each is the page's own write. */
export type RowActionHandlers = {
  readonly force: (entry: ProcessEntry) => void;
  readonly untrack: (entry: ProcessEntry) => void;
  readonly cancel: (entry: ProcessEntry) => void;
  readonly removeQueued: (entry: ProcessEntry) => void;
};

/** The actions that ask before they act: running over the budget, freeing a slot, and ending the entry. */
type Asked = {
  readonly action: keyof RowActionHandlers;
  readonly entry: ProcessEntry;
  readonly text: AskText;
  readonly open: boolean;
};

/** What a confirm dialog says for one act: its title, what follows the command in its body, and its button. */
type AskText = {
  readonly title: string;
  readonly description: string;
  readonly verb: string;
};

const ASKS: Record<"force" | "untrack", AskText> = {
  force: {
    description:
      "runs now, over the CPU/memory budget and ahead of the queue. Its load counts from then on, so what waits behind it waits for that room too.",
    title: "Run it now?",
    verb: "Force run",
  },
  untrack: {
    description:
      "keeps running, but the queue no longer counts its load. Its slot is free, so the next build in line may start in it now, beside it.",
    title: "Stop counting it?",
    verb: "Stop counting",
  },
};

/** How an entry ends: the menu's name for it (also the dialog's button) and the dialog's texts. */
const ENDS: Record<"queued" | "service" | "process", AskText> = {
  process: {
    description:
      "is killed now. Work it has not saved is lost, and the session that asked for it sees it fail.",
    title: "Kill the process?",
    verb: "Kill process",
  },
  queued: {
    description:
      "is removed only if it is still queued. If it has already started, it keeps running.",
    title: "Take it out of the queue?",
    verb: "Remove from queue",
  },
  service: {
    description: "is stopped now and stays stopped until something starts it again.",
    title: "Stop the service?",
    verb: "Stop service",
  },
};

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
  const end = ENDS[queued ? "queued" : entry.service ? "service" : "process"];
  // Queue updates must not retarget an open confirmation or change what it says.
  function ask(action: Asked["action"], text: AskText) {
    setAsking({ action, entry, open: true, text });
  }
  function close() {
    if (asking?.open) {
      setAsking({ ...asking, open: false });
    }
  }
  return (
    <>
      <span className="inline-flex items-center justify-end gap-1">
        {queued ? (
          <Button
            aria-label={`Force run ${entry.command}`}
            className="max-sm:hidden"
            onClick={() => ask("force", ASKS.force)}
            size="inline"
            variant="outline"
          >
            <PlayIcon data-icon="inline-start" />
            Force run
          </Button>
        ) : null}
        <DropdownMenu>
          <DropdownMenuTrigger
            render={
              <Button
                aria-label={`Actions for ${entry.command}`}
                size="inline"
                iconOnly
                variant="ghost"
              />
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
                <DropdownMenuItem className="sm:hidden" onClick={() => ask("force", ASKS.force)}>
                  <PlayIcon /> Force run
                </DropdownMenuItem>
              ) : null}
              {untrackable ? (
                <DropdownMenuItem onClick={() => ask("untrack", ASKS.untrack)}>
                  <UnlinkIcon />
                  <span className="flex min-w-0 flex-col">
                    Stop counting
                    <span className="text-xs font-normal text-muted-foreground">
                      Frees its slot; the process keeps running
                    </span>
                  </span>
                </DropdownMenuItem>
              ) : null}
              <DropdownMenuItem
                onClick={() => ask(queued ? "removeQueued" : "cancel", end)}
                variant="destructive"
              >
                <XIcon /> {end.verb}
              </DropdownMenuItem>
            </DropdownMenuGroup>
          </DropdownMenuContent>
        </DropdownMenu>
      </span>
      {asking === null ? null : (
        <ConfirmDialog
          cancelLabel="Keep it"
          confirmLabel={asking.text.verb}
          description={
            <>
              <code className="break-all">{asking.entry.command}</code> {asking.text.description}
            </>
          }
          destructive={asking.action === "cancel" || asking.action === "removeQueued"}
          onConfirm={() => {
            if (asking.open) {
              close();
              actions[asking.action](asking.entry);
            }
          }}
          onOpenChange={(open) => (open ? undefined : close())}
          open={asking.open}
          title={asking.text.title}
        />
      )}
    </>
  );
}
