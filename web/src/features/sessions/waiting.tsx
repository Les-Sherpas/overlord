import type { WaitingOn } from "@overlord/api/client/types.gen";
import { TriangleAlertIcon } from "lucide-react";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { followInApp, type InAppLink } from "@/lib/links";

/**
 * The fact on one line: the warning colour and icon when unknown, its ticket as a link when it waits behind one.
 */
export function WaitingLine({
  waiting,
  ticketLink,
  lead = false,
}: {
  readonly waiting: WaitingOn;
  readonly ticketLink: (slug: string) => InAppLink;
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
        title={lead ? waiting.text : undefined}
      >
        {waiting.text}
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
      <TooltipContent>{waiting.detail}</TooltipContent>
    </Tooltip>
  );
}
