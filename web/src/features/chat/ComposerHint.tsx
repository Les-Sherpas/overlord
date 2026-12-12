import { cn } from "cn";
import type { ReactNode } from "react";
import { SHIFT } from "./keys";

/**
 * A key as a hint spells it: 11px mono in a muted cap with a faint ring. Not on a touch screen, whose keyboard has no
 * such key: the controls there say the same with a button.
 */
export function Kbd({
  children,
  className,
}: {
  readonly children: ReactNode;
  readonly className?: string;
}) {
  return (
    <kbd
      className={cn(
        "rounded-sm border border-b-2 border-border bg-card px-1 py-px text-2xs font-medium text-muted-foreground pointer-coarse:hidden",
        className,
      )}
    >
      {children}
    </kbd>
  );
}

/**
 * The other keys the idle bar offers after "Enter starts a new turn": a new line, commands, files, tickets. Drawn on
 * the under-line's right where there is room, and cut entirely on a phone, where the box and the buttons do the job.
 */
export function Keys({ tickets }: { readonly tickets: string }) {
  return (
    <span className="flex items-center gap-1">
      <Kbd>{SHIFT}Enter</Kbd> new line
      <span aria-hidden="true">·</span>
      <Kbd>/</Kbd> commands
      <span aria-hidden="true">·</span>
      <Kbd>@</Kbd> files
      <span aria-hidden="true">·</span>
      <Kbd>$</Kbd> {tickets}
    </span>
  );
}
