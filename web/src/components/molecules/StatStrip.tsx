import { cn } from "cn";
import type { ReactNode } from "react";
import { Legend } from "@/components/atoms/Legend";
import type { BarPart } from "@/components/atoms/SplitBar";

/**
 * The line over a table that answers the owner's first question before they read a row: `lead` (how many), then the
 * classes of the tally as the kit's `Legend` (a part with nothing in it draws nothing), and an optional `note` after
 * them. `label` names the region. `bare` drops the frame on a phone, so the strip stays one line and the first row
 * stays high.
 */
export function StatStrip({
  label,
  lead,
  parts,
  note,
  middle,
  end,
  bare = false,
}: {
  readonly label: string;
  readonly lead: ReactNode;
  readonly parts: readonly BarPart[];
  readonly note?: ReactNode;
  /** Controls in the empty space between the tally and `end`. */
  readonly middle?: ReactNode | undefined;
  /** A control at the right end of the strip. */
  readonly end?: ReactNode | undefined;
  readonly bare?: boolean;
}) {
  return (
    <section
      aria-label={label}
      className={cn(
        "flex min-h-8 flex-wrap items-center gap-x-5 gap-y-1 rounded-md border bg-card px-3 py-1.5 text-xs text-muted-foreground",
        bare && "max-md:min-h-0 max-md:gap-x-3 max-md:border-0 max-md:bg-transparent max-md:p-0",
      )}
    >
      <span className="text-foreground tabular-nums">{lead}</span>
      <Legend parts={parts} />
      {note}
      {middle === undefined ? null : <div className="flex flex-1 justify-center">{middle}</div>}
      {end === undefined ? null : <div className="ml-auto">{end}</div>}
    </section>
  );
}
