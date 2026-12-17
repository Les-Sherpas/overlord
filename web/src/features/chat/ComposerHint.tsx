import { cn } from "cn";
import type { ReactNode } from "react";
import { composerText } from "./composer.i18n";
import { SHIFT } from "./keys";

/**
 * A key as a hint spells it: 11px mono in a muted cap with a faint ring. Not on a touch screen, whose keyboard has no
 * such key: the controls there say the same with a button. The composer's own key, lighter in the running text of its
 * hints than `components/ui/kbd`'s keycap, which labels shortcuts in menus and tooltips.
 */
export function HintKey({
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
 * The other keys the idle bar offers after "Enter starts a new turn": a new line, commands, files, tickets, dashboard items. Drawn on
 * the under-line's right where there is room, the last ones leaving first as the line narrows (so the sentence on the
 * left is never cut), and cut entirely on a phone, where the box and the buttons do the job.
 */
export function Keys({ tickets }: { readonly tickets: string }) {
  return (
    <span className="flex items-center gap-1">
      <HintKey>
        {SHIFT}
        {composerText("enterKey")}
      </HintKey>{" "}
      {composerText("newLine")}
      <span aria-hidden="true">·</span>
      <HintKey>/</HintKey> {composerText("commands")}
      <span className="contents @max-[640px]:hidden">
        <span aria-hidden="true">·</span>
        <HintKey>@</HintKey> {composerText("files")}
      </span>
      <span className="contents @max-[800px]:hidden">
        <span aria-hidden="true">·</span>
        <HintKey>$</HintKey> {tickets}
        <span aria-hidden="true">·</span>
        <HintKey>%</HintKey> {composerText("dashboard")}
      </span>
    </span>
  );
}
