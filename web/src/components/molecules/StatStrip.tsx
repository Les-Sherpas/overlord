import { cn } from "cn";
import type { ComponentProps, ReactNode } from "react";
import { StatusDot } from "@/components/atoms/StatusDot";

/**
 * One class of a tally: a square in its `tone`, the bold count and its word. A class with nothing in it draws nothing.
 * Drawn as an `li`, inside a `StatStrip`.
 */
export function StatSegment({
  count,
  tone,
  label,
}: {
  readonly count: number;
  readonly tone: NonNullable<ComponentProps<typeof StatusDot>["tone"]>;
  readonly label: string;
}) {
  if (count === 0) {
    return null;
  }
  return (
    <li className="flex items-center gap-1.5">
      <StatusDot shape="square" tone={tone} />
      <span className="font-medium text-foreground tabular-nums">{count}</span>
      <span>{label}</span>
    </li>
  );
}

/**
 * The line over a table that answers the owner's first question before they read a row: `lead` (how many), the
 * `StatSegment`s of its classes, and an optional `note` after them. `label` names the region. `bare` drops the frame
 * on a phone, so the strip stays one line and the first row stays high.
 */
export function StatStrip({
  label,
  lead,
  note,
  bare = false,
  children,
}: {
  readonly label: string;
  readonly lead: ReactNode;
  readonly note?: ReactNode;
  readonly bare?: boolean;
  readonly children: ReactNode;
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
      <ul className={cn("flex flex-wrap items-center gap-x-4 gap-y-1", bare && "max-md:gap-x-3")}>
        {children}
      </ul>
      {note}
    </section>
  );
}
