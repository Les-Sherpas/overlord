import { cn } from "cn";
import { ChevronDownIcon } from "lucide-react";
import type { ComponentProps, ReactNode } from "react";
import { Button } from "@/components/atoms/Button";
import { CHIP_INK, chipTone } from "./chipTone";

/**
 * The chip's fill: `plain` the neutral one; `auto` while Mimic's auto router picks the model (`mimic/auto*`); `fallback`
 * when a fallback provider, not Mimic's pool, served the last request.
 */
export type ChipTone = "plain" | "auto" | "fallback";

/** On a coloured fill the chip's muted glyphs and dots take the fill's own text colour, dimmed, for contrast. */
const TINTED = "[&_.text-muted-foreground]:text-current [&_.text-muted-foreground]:opacity-70";

const TONES: Readonly<Record<ChipTone, string>> = {
  auto: cn(
    chipTone({ tone: "accent" }),
    CHIP_INK.accent,
    `hover:bg-accent/70 aria-expanded:bg-accent/70 ${TINTED}`,
  ),
  fallback: cn(
    chipTone({ tone: "info" }),
    CHIP_INK.info,
    `hover:bg-info-soft/70 aria-expanded:bg-info-soft/70 ${TINTED}`,
  ),
  plain: cn(
    chipTone({ tone: "neutral" }),
    "text-foreground ring-border-faint hover:bg-surface-3 aria-expanded:bg-surface-3",
  ),
};

/**
 * The model and thinking chip: glyphs and values, in the one control row, always drawn (the model is never hidden in a
 * menu), the trigger of the popover above itself; the popover's trigger props (click, `aria-expanded`, ref) pass
 * through. 28px, 44px on touch. It is the row's one item that shrinks: the row gives up the caret, then the value's
 * letters, before it pushes Send past its edge (a phone's 44px buttons leave it the least room).
 */
export function MetaChip({
  children,
  label,
  tone = "plain",
  ...props
}: Omit<ComponentProps<typeof Button>, "aria-label" | "className" | "size" | "variant"> & {
  readonly children: ReactNode;
  readonly label: string;
  readonly tone?: ChipTone;
}) {
  return (
    <Button
      {...props}
      aria-label={label}
      className={cn(
        "max-w-[60%] min-w-0 shrink gap-1.25 @max-composer-tight:gap-1 @max-composer-tight:px-1 pointer-coarse:min-w-11 font-medium shadow-none",
        TONES[tone],
      )}
      data-tone={tone}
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
    <span className={cn("min-w-0 truncate @max-[600px]:max-w-29 @max-[345px]:hidden", className)}>
      {children}
    </span>
  );
}

/** The chip's chevron in its muted voice. */
export function ChipChevron() {
  return (
    <span className="text-muted-foreground @max-composer-tight:hidden">
      <ChevronDownIcon aria-hidden="true" className="size-2.75 shrink-0" />
    </span>
  );
}
