import { cn } from "cn";
import { ChevronDownIcon, TriangleAlertIcon } from "lucide-react";
import { type ReactNode, useId, useState } from "react";
import { Button } from "@/components/ui/button";
import { Collapsible, CollapsibleContent, CollapsibleTrigger } from "@/components/ui/collapsible";
import { useIsMobile } from "@/components/ui/use-mobile";
import { needsBandText } from "./NeedsBand.i18n";

/** A row of the band: a badge, who, what and its action on one line that wraps. */
export const BAND_ROW = "flex min-h-8 flex-wrap items-center gap-x-2 gap-y-1 py-1";

/**
 * The one warn band what blocks the owner is drawn in, in the Brief, on a home no session leads and above the table on Tasks:
 * every row in it blocks (an ask, a stopped session, an alert). It opens by default, and its first row, the first
 * blocking item with its action, stays open even folded. Below 768px it folds, behind a 44px control, to `line`, which
 * names who; at the desk every row shows. `rows` are its `<li>`s, the first blocking one first.
 */
export function NeedsBand({
  className,
  folded = false,
  label,
  line,
  noun,
  rows,
}: {
  readonly className?: string;
  /** It starts folded on a phone: over a chat, where the thread needs the room, only its first row shows at first. */
  readonly folded?: boolean;
  /** Its heading and accessible name. */
  readonly label: string;
  /** The folded line: who waits and how. */
  readonly line: string;
  /** What the fold control shows or hides: "Show what needs you". */
  readonly noun: string;
  readonly rows: readonly ReactNode[];
}) {
  const id = useId();
  const [open, setOpen] = useState(!folded);
  const phone = useIsMobile();
  // At the desk every row shows: only a phone folds.
  const shown = open || !phone;
  // The first row stays open while folded, so only a band of two rows or more folds.
  const folds = rows.length > 1;
  const [first, ...rest] = rows;
  return (
    // i18n-ignore: an element id
    <section aria-labelledby={`${id}-title`} className={cn("text-sm", className)}>
      <Collapsible
        className="flex flex-col rounded-lg border border-warn-border bg-warn-soft text-warn"
        onOpenChange={setOpen}
        open={shown}
      >
        <header className="flex min-h-8 items-center gap-2 py-0.5 pr-1.5 pl-3">
          <TriangleAlertIcon aria-hidden="true" className="size-4 shrink-0" />
          {/* i18n-ignore: an element id */}
          <h2 className="font-semibold" id={`${id}-title`}>
            {label}
          </h2>
          {folds ? (
            <>
              <span
                className={cn(
                  "min-w-0 flex-1 py-1 text-xs text-pretty tabular-nums md:hidden",
                  open && "hidden",
                )}
              >
                {line}
              </span>
              <CollapsibleTrigger
                aria-label={needsBandText(open ? "hide" : "show", { rows: noun })}
                className="ml-auto md:hidden"
                render={<Button size="icon-sm" variant="ghost" />}
              >
                <ChevronDownIcon className={cn("transition-transform", open && "rotate-180")} />
              </CollapsibleTrigger>
            </>
          ) : null}
        </header>
        <ul className={LIST}>{first}</ul>
        {folds ? (
          <CollapsibleContent>
            <ul className={LIST}>{rest}</ul>
          </CollapsibleContent>
        ) : null}
      </Collapsible>
    </section>
  );
}

/** The band's rows, a rule between each: the first row, then the ones a phone folds, each list ruled from the one above. */
const LIST =
  "flex flex-col divide-y divide-warn-border border-t border-warn-border *:pr-1.5 *:pl-3";
