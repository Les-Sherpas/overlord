import type { WaitingOn } from "@overlord/api/client/types.gen";
import { waitingLine, waitingSentence, waitingWords } from "@overlord/core/sessions/waiting";
import { cn } from "cn";
import { ChevronDownIcon, TriangleAlertIcon } from "lucide-react";
import { useId, useRef, useState } from "react";
import { Markdown, NoImage } from "@/components/Markdown";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { followInApp, type InAppLink } from "@/lib/links";
import { sessionsText } from "./sessions.i18n";
import { useClamped } from "./useClamped";

/**
 * The fact on one line: the warning colour and icon when unknown, its ticket as a link when it waits behind one. A wait
 * on a note appends the note as one plain line (`withNote`, a row's read); a panel that draws the note itself passes
 * `false`, so the same words never appear twice.
 */
export function WaitingLine({
  waiting,
  ticketLink,
  withNote = true,
  lead = false,
}: {
  readonly waiting: WaitingOn;
  readonly ticketLink: (slug: string) => InAppLink;
  readonly withNote?: boolean;
  /** The fact is the row's first line (the Status column): a plain wait reads in the text colour, medium weight. */
  readonly lead?: boolean;
}) {
  const unknown = waiting.kind === "unknown";
  const link = waiting.ticket === undefined ? null : ticketLink(waiting.ticket);
  const plain = lead ? "text-foreground font-medium" : "text-muted-foreground";
  const tone = unknown ? "text-warn" : link === null ? plain : "text-primary";
  const words = (
    <>
      {unknown ? <TriangleAlertIcon aria-hidden="true" className="size-3.5 shrink-0" /> : null}
      <span
        className={lead ? "min-w-0 truncate" : "line-clamp-2 min-w-0 [overflow-wrap:anywhere]"}
        title={lead ? waitingLine(waiting) : undefined}
      >
        {withNote ? waitingLine(waiting) : waitingWords(waiting)}
      </span>
    </>
  );
  const className = `inline-flex max-w-full min-w-0 items-center gap-1 text-xs ${tone}`;
  return (
    <Tooltip>
      <TooltipTrigger
        render={
          link === null ? (
            <span className={className}>{words}</span>
          ) : (
            <a
              className={`${className} rounded-sm underline-offset-2 hover:underline focus-visible:ring-3 focus-visible:ring-ring/50 focus-visible:outline-none`}
              href={link.href}
              onClick={(event) => followInApp(event, link.follow)}
            >
              {words}
            </a>
          )
        }
      />
      <TooltipContent>{waitingSentence(waiting)}</TooltipContent>
    </Tooltip>
  );
}

/**
 * A pin's question as the panel's waiting block: its title in medium weight, then the note's Markdown body as a block of
 * its own (the same Markdown the Brief draws), closed to four lines with the whole of it a press away. A note that is a
 * title alone has nothing to open, so it draws the title and stops.
 */
export function PinQuestion({
  waiting,
  note,
  noteBody,
  detail,
  ticketLink,
}: {
  readonly waiting: WaitingOn;
  readonly note: string;
  readonly noteBody: string | undefined;
  readonly detail: string;
  readonly ticketLink: (slug: string) => InAppLink;
}) {
  const [open, setOpen] = useState(false);
  const id = useId();
  const noteId = `${id}-note`;
  const text = useRef<HTMLDivElement>(null);
  const clamped = useClamped(text, noteBody ?? "", open);
  return (
    <div className="flex min-w-0 flex-col gap-1.5" data-slot="ticket-waiting">
      <WaitingLine ticketLink={ticketLink} waiting={waiting} withNote={false} />
      <span className="text-muted-foreground text-xs">{detail}</span>
      <span
        className="min-w-0 text-sm font-medium [overflow-wrap:anywhere]"
        data-slot="ticket-waiting-title"
      >
        {note}
      </span>
      {noteBody === undefined ? null : (
        <div
          className={cn(
            "min-w-0 max-w-prose text-sm leading-relaxed [--chat-para:0.6em] [overflow-wrap:anywhere]",
            !open && "line-clamp-4",
          )}
          data-slot="ticket-waiting-note"
          id={noteId}
          ref={text}
        >
          <Markdown breaks image={NoImage} text={noteBody} />
        </div>
      )}
      {noteBody === undefined || !(clamped || open) ? null : (
        <button
          aria-controls={noteId}
          aria-expanded={open}
          className="inline-flex w-fit items-center gap-0.5 rounded-sm px-0.5 font-medium text-primary text-xs focus-visible:ring-3 focus-visible:ring-ring/50 focus-visible:outline-none pointer-coarse:min-h-11"
          onClick={() => setOpen((was) => !was)}
          type="button"
        >
          {open ? sessionsText("lessNote") : sessionsText("wholeNote")}
          <ChevronDownIcon
            aria-hidden="true"
            className={cn("size-3 transition-transform", open && "rotate-180")}
          />
        </button>
      )}
    </div>
  );
}
