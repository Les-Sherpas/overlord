/**
 * The watcher's current summary as the panel's "Now" line: its Markdown on two lines, the whole of it once its toggle
 * is pressed (the toggle shows only when the summary is cut). Every revision it replaced is in the history under it
 * (`TicketHistory`), so this is only what the ticket holds right now.
 */

import { cn } from "cn";
import { ChevronDownIcon } from "lucide-react";
import { useRef, useState } from "react";
import { Button } from "@/components/atoms/Button";
import { Markdown, NoImage } from "@/components/organisms/Markdown";
import { useClamped } from "./useClamped";

export function NowLine({
  summary,
  held,
}: {
  readonly summary: string;
  /** A held state (`SubjectRow.held`) reads dimmed: nothing updates it while nobody works the ticket. */
  readonly held: boolean;
}) {
  const [open, setOpen] = useState(false);
  const text = useRef<HTMLDivElement>(null);
  const clamped = useClamped(text, summary, open);
  return (
    <div className="flex min-w-0 gap-2 text-sm leading-relaxed" data-slot="now-line">
      <span className="shrink-0 pt-px font-semibold text-2xs text-subtle-foreground uppercase tracking-wider">
        Now
      </span>
      <div className="min-w-0 flex-1" data-slot="ticket-summary">
        <div
          className={cn(
            "min-w-0 [overflow-wrap:anywhere] [&_a]:underline [&_p]:m-0 [&_p]:inline",
            !open && "line-clamp-2",
            held && "text-muted-foreground",
          )}
          ref={text}
        >
          <Markdown image={NoImage} text={summary} />
        </div>
        {clamped || open ? (
          <Button
            aria-expanded={open}
            className="mt-0.5 gap-0.5 rounded-sm px-0.5 font-medium text-xs pointer-coarse:min-h-11"
            onClick={() => setOpen((was) => !was)}
            size="flush"
            variant="link"
          >
            The whole summary
            <ChevronDownIcon
              aria-hidden="true"
              className={cn("size-3 transition-transform", open && "rotate-180")}
            />
          </Button>
        ) : null}
      </div>
    </div>
  );
}
