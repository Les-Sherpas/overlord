import { cn } from "cn";
import type { ComponentProps, ReactNode } from "react";
import { Button } from "@/components/ui/button";

/** The chip's chevron, 11px. */
function Chevron() {
  return (
    <svg
      aria-hidden="true"
      className="size-2.75 shrink-0"
      fill="none"
      stroke="currentColor"
      strokeLinecap="round"
      strokeLinejoin="round"
      strokeWidth="2"
      viewBox="0 0 24 24"
    >
      <path d="m6 9 6 6 6-6" />
    </svg>
  );
}

/**
 * The model and thinking chip: glyphs and values, in the one control row, always drawn (the model is never hidden in a
 * menu), the trigger of the popover above itself; the popover's trigger props (click, `aria-expanded`, ref) pass
 * through. 28px, 44px on touch. It is the row's one item that shrinks: the row gives up the caret, then the value's
 * letters, before it pushes Send past its edge (a phone's 44px buttons leave it the least room).
 */
export function MetaChip({
  children,
  label,
  ...props
}: Omit<ComponentProps<typeof Button>, "aria-label" | "className" | "size" | "variant"> & {
  readonly children: ReactNode;
  readonly label: string;
}) {
  return (
    <Button
      {...props}
      aria-label={label}
      className="max-w-[60%] min-w-0 shrink gap-1.25 @max-[430px]:gap-1 @max-[430px]:px-1 pointer-coarse:min-w-11 bg-muted font-medium text-foreground shadow-none ring-1 ring-border-faint ring-inset hover:bg-surface-3 aria-expanded:bg-surface-3"
      size="compact"
      variant="ghost"
    >
      {children}
    </Button>
  );
}

/** The chip's value: capped at 116px under 520px of bar, cut to what the row leaves it, gone under 300px, where the chip's glyph shows in its place. */
export function ChipValue({
  children,
  className,
}: {
  readonly children: ReactNode;
  readonly className?: string;
}) {
  return (
    <span className={cn("min-w-0 truncate @max-[520px]:max-w-29 @max-[300px]:hidden", className)}>
      {children}
    </span>
  );
}

/** The chip's chevron in its muted voice. */
export function ChipChevron() {
  return (
    <span className="text-muted-foreground @max-[430px]:hidden">
      <Chevron />
    </span>
  );
}
