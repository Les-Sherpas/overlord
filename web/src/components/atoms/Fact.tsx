import { cn } from "cn";
import type { ReactNode } from "react";

/**
 * One fact of a `dl` grid: its label, then what it says. `split` sizes them apart, a small label beside body text, for a
 * dialog's summary; by default both take the grid's text size.
 */
export function Fact({
  label,
  split = false,
  children,
}: {
  readonly label: string;
  readonly split?: boolean;
  readonly children: ReactNode;
}) {
  return (
    <>
      <dt className={cn("text-muted-foreground", split && "text-xs leading-5")}>{label}</dt>
      <dd className={cn("min-w-0 text-pretty [overflow-wrap:anywhere]", split && "text-sm")}>
        {children}
      </dd>
    </>
  );
}
