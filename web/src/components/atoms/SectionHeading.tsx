import { cva, type VariantProps } from "class-variance-authority";
import { cn } from "cn";
import type { ComponentProps } from "react";

/**
 * The look of a small uppercase heading over a block of rows. `marker` prefixes a primary-coloured `#`; `rule` draws a
 * faint rule under it; `tracking="wide"` spaces the letters out for a part title in settings. For an element that is not a heading (a menu's group label) use this on its own element.
 */
export const sectionHeading = cva("font-semibold uppercase", {
  variants: {
    size: { xs: "text-xs", "2xs": "text-2xs" },
    tone: {
      muted: "text-muted-foreground",
      foreground: "text-foreground",
      attention: "text-purple",
    },
    tracking: { tight: "tracking-caps-tight", wide: "tracking-caps" },
    marker: { true: "before:text-primary before:content-['#_'_/_'']", false: "" },
    rule: { true: "border-b border-border-faint pb-1", false: "" },
  },
  defaultVariants: { size: "xs", tone: "muted", tracking: "tight", marker: false, rule: false },
});

type Heading = "h2" | "h3" | "h4" | "div";

export function SectionHeading({
  as: Tag = "h3",
  size,
  tone,
  tracking,
  marker,
  rule,
  className,
  ...props
}: Omit<ComponentProps<"h3">, "ref"> &
  VariantProps<typeof sectionHeading> & { readonly as?: Heading }) {
  return (
    <Tag
      className={cn(sectionHeading({ size, tone, tracking, marker, rule }), className)}
      {...props}
    />
  );
}
