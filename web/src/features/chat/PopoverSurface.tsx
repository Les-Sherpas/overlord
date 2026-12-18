import { MOTION_DURATION_S, MOTION_EASE } from "@overlord/core/tokens/motion";
import { cn } from "cn";
import type { ComponentProps, ReactNode } from "react";
import { sectionHeading } from "@/components/atoms/SectionHeading";

/** A popup heading's look, for a menu's own label element: uppercase 11px, inset like the rows under it. */
export const POPOVER_HEADING = cn("px-2 pt-1.5 pb-1", sectionHeading({ size: "2xs" }));

/**
 * A popup in the command bar's grammar: a popover surface at elevation 2 with a hairline ring, a one-line heading
 * (`PopoverHeading`), and rows of 32px whose highlighted one takes the accent. It draws no positioning: the caller's
 * classes or `anchor` place it. A menu by default (`role` overrides: a listbox of completions, a status line). Reduced
 * motion stops its entrance.
 */
export function PopoverSurface({
  children,
  className,
  label,
  style,
  ...props
}: ComponentProps<"div"> & { readonly label?: string }) {
  return (
    <div
      aria-label={label}
      className={cn(
        "z-pane-popover rounded-md bg-popover p-1 text-popover-foreground shadow-md ring-1 ring-foreground/8",
        "duration-(--motion-duration) ease-(--ease-out) data-open:animate-in data-open:fade-in-0 data-open:slide-in-from-bottom-1 motion-reduce:animate-none",
        className,
      )}
      role="menu"
      style={{
        animationDuration: `${MOTION_DURATION_S}s`,
        animationTimingFunction: MOTION_EASE.join(","),
        ...style,
      }}
      {...props}
    >
      {children}
    </div>
  );
}

/** The popup's heading: what it is, and the keys that drive it (`Kbd variant="hint"`). */
export function PopoverHeading({
  children,
  keys,
}: {
  readonly children: ReactNode;
  readonly keys?: ReactNode;
}) {
  return (
    <div className={cn("flex items-center justify-between gap-2.5", POPOVER_HEADING)}>
      <span>{children}</span>
      {keys === undefined ? null : (
        <span className="flex items-center gap-1 tracking-normal normal-case">{keys}</span>
      )}
    </div>
  );
}
