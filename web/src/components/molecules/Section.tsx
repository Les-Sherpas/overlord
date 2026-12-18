import { cn } from "cn";
import { type ReactNode, useId } from "react";
import { Count } from "@/components/atoms/Count";
import { SectionHeading } from "@/components/atoms/SectionHeading";
import { ROW_FOCUS } from "@/lib/rowFocus";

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
        <SectionHeading as="h2" id={id} marker>
          {title}
        </SectionHeading>
        {count === undefined ? null : (
          <Count className="text-xs text-muted-foreground" value={count} />
        )}
        {action === undefined ? null : <div className="ml-auto">{action}</div>}
      </header>
      <div className="flex flex-col gap-1">{children}</div>
    </section>
  );
}
