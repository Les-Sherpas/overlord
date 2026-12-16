import { cn } from "cn";
import { type ReactNode, useId } from "react";
import { Count } from "@/components/ui/count";

/**
 * The focus of a plain `<button>` row or `<a>` link on the panel: the solid 2px ring-coloured outline buttons draw (3:1
 * on every surface, WCAG 1.4.11), so a keyboard reader sees one focus language, never the browser's outline.
 */
export const ROW_FOCUS =
  "rounded-md outline-none focus-visible:outline-2 focus-visible:outline-solid focus-visible:outline-offset-2 focus-visible:outline-ring";

/** A `<details>` summary on the panel: a 44px row on touch, the row focus ring on a keyboard. */
export const SUMMARY = `w-fit cursor-pointer pointer-coarse:flex pointer-coarse:min-h-11 pointer-coarse:items-center ${ROW_FOCUS}`;

/**
 * One section of the panel: its heading, a count after it, then its rows. `anchor` is the id a jump link or a glance
 * chip moves focus to. `tone` "accent" sets the section on the primary's quiet fill, for the one section that is the
 * owner's own queue. `action`, a control on the section as a whole, sits at the heading row's end. `head` adds classes
 * to the heading row, over its own.
 */
export function Section({
  title,
  count,
  anchor,
  tone,
  action,
  head,
  children,
}: {
  readonly title: string;
  readonly count?: number | undefined;
  readonly anchor?: string;
  readonly tone?: "accent";
  readonly action?: ReactNode;
  readonly head?: string;
  readonly children: ReactNode;
}) {
  const id = useId();
  return (
    <section
      aria-labelledby={id}
      className={cn(
        "flex scroll-mt-4 flex-col gap-1",
        ROW_FOCUS,
        tone === "accent" && "rounded-lg border border-accent-border bg-accent px-3 py-2",
      )}
      id={anchor}
      tabIndex={anchor === undefined ? undefined : -1}
    >
      <header
        className={cn(
          "flex flex-wrap items-center gap-x-2 gap-y-1 border-b pb-1",
          tone === "accent" && "border-accent-border",
          head,
        )}
      >
        <h2
          className="text-xs font-semibold tracking-wide text-muted-foreground uppercase before:text-primary before:content-['#_'_/_'']"
          id={id}
        >
          {title}
        </h2>
        {count === undefined ? null : (
          <Count className="text-xs text-muted-foreground" value={count} />
        )}
        {action === undefined ? null : <div className="ml-auto">{action}</div>}
      </header>
      <div className="flex flex-col gap-1">{children}</div>
    </section>
  );
}
