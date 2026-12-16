import { MOTION_DURATION_S, MOTION_EASE } from "@overlord/core/tokens/motion";
import { cn } from "cn";
import type { ComponentProps, ReactNode } from "react";
import { HintKey } from "./ComposerHint";

/**
 * A popup in the command bar's grammar: a 10px popover surface at elevation 2 with a hairline ring, a one-line heading
 * (uppercase 11px, its keys on the right), and rows of 32px whose highlighted one takes the accent. It draws no
 * positioning: `anchor` in the bar's own box places it. Reduced motion stops its entrance.
 */
export function PopoverSurface({
  children,
  className,
  label,
  ...props
}: ComponentProps<"div"> & { readonly label: string }) {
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
      }}
      {...props}
    >
      {children}
    </div>
  );
}

/** The popup's heading: what it is, and the keys that drive it. */
export function PopoverHeading({
  children,
  keys,
}: {
  readonly children: ReactNode;
  readonly keys?: ReactNode;
}) {
  return (
    <div className="flex items-center justify-between gap-2.5 px-2 pt-1.5 pb-1 text-(length:--text-2xs) font-semibold tracking-[0.025em] text-muted-foreground uppercase">
      <span>{children}</span>
      {keys === undefined ? null : (
        <span className="flex items-center gap-1 normal-case tracking-normal">{keys}</span>
      )}
    </div>
  );
}

/** One key of a popup's heading. */
export function PopoverKey({ children }: { readonly children: ReactNode }) {
  return <HintKey>{children}</HintKey>;
}
