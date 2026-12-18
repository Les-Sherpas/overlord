import { cva, type VariantProps } from "class-variance-authority";
import { cn } from "cn";

const kbdVariants = cva("", {
  defaultVariants: { variant: "default" },
  variants: {
    variant: {
      default:
        "pointer-events-none inline-flex h-5 w-fit min-w-5 items-center justify-center gap-1 rounded-sm border bg-muted px-1 font-mono text-2xs font-medium text-muted-foreground select-none in-data-[slot=tooltip-content]:bg-background/20 in-data-[slot=tooltip-content]:text-background dark:in-data-[slot=tooltip-content]:bg-background/10 [&_svg:not([class*='size-'])]:size-3",
      hint: "rounded-sm border border-b-2 border-border bg-card px-1 py-px text-2xs font-medium text-muted-foreground pointer-coarse:hidden",
    },
  },
});

/**
 * A key. `default` is the keycap that labels shortcuts in menus and tooltips; `hint` is the lighter key in the running
 * text of the composer's hints, hidden on a touch screen whose keyboard has no such key.
 */
function Kbd({
  className,
  variant,
  ...props
}: React.ComponentProps<"kbd"> & VariantProps<typeof kbdVariants>) {
  return (
    <kbd
      data-slot="kbd"
      data-variant={variant ?? "default"}
      className={cn(kbdVariants({ variant }), className)}
      {...props}
    />
  );
}

export { Kbd };
