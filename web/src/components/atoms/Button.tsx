import { Button as ButtonPrimitive } from "@base-ui/react/button";
import { cva, type VariantProps } from "class-variance-authority";
import { cn } from "cn";
import { Tip } from "@/components/atoms/Tooltip";

const buttonVariants = cva(
  "group/button inline-flex shrink-0 items-center justify-center rounded-lg border border-transparent bg-clip-padding text-sm font-medium whitespace-nowrap transition-all select-none focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring active:not-aria-[haspopup]:translate-y-px disabled:pointer-events-none disabled:opacity-50 aria-invalid:border-destructive aria-invalid:ring-3 aria-invalid:ring-destructive/20 dark:aria-invalid:ring-destructive/40 [&_svg]:pointer-events-none [&_svg]:shrink-0 [&_svg:not([class*='size-'])]:size-4",
  {
    variants: {
      variant: {
        default: "border-primary bg-primary text-primary-foreground hover:bg-primary/90",
        outline:
          "border-border bg-card text-foreground hover:border-border-strong hover:bg-muted aria-expanded:bg-muted aria-expanded:text-foreground",
        secondary:
          "border-border bg-secondary text-secondary-foreground hover:bg-surface-3 aria-expanded:bg-secondary aria-expanded:text-secondary-foreground",
        ghost:
          "border-border bg-card text-muted-foreground hover:bg-muted hover:text-foreground aria-expanded:bg-muted aria-expanded:text-foreground",
        destructive:
          "border-destructive-border bg-destructive-soft text-destructive hover:bg-destructive-border focus-visible:border-destructive/40 focus-visible:ring-destructive/20",
        link: "h-auto px-0 text-primary underline-offset-4 hover:underline",
      },
      size: {
        default:
          "h-8 gap-1.5 px-2.5 pointer-coarse:h-11 has-data-[icon=inline-end]:pr-2 has-data-[icon=inline-start]:pl-2",
        xs: "h-6 gap-1 rounded-[min(var(--radius-md),10px)] px-2 text-xs pointer-coarse:h-11 pointer-coarse:min-w-11 in-data-[slot=button-group]:rounded-lg has-data-[icon=inline-end]:pr-1.5 has-data-[icon=inline-start]:pl-1.5 [&_svg:not([class*='size-'])]:size-3",
        sm: "h-7 gap-1.5 rounded-md px-2 text-xs pointer-coarse:h-11 pointer-coarse:min-w-11 in-data-[slot=button-group]:rounded-lg has-data-[icon=inline-end]:pr-1.5 has-data-[icon=inline-start]:pl-1.5 [&_svg:not([class*='size-'])]:size-3.5",
        lg: "h-9 gap-1.5 px-2.5 pointer-coarse:h-11 has-data-[icon=inline-end]:pr-2 has-data-[icon=inline-start]:pl-2",
        /** The command bar's control (the composer): 28px, 6px radius, 14px icon; 44px on touch. DESIGN.md, Buttons. */
        compact:
          "h-7 gap-1.5 rounded-md px-2 text-xs pointer-coarse:h-11 has-data-[icon=inline-end]:pr-1.5 has-data-[icon=inline-start]:pl-1.5 [&_svg:not([class*='size-'])]:size-3.5",
        /** A header bar's control: `--header-control-h` tall, border included, like every other control there. */
        header:
          "h-header-control gap-1.5 px-2.5 has-data-[icon=inline-end]:pr-2 has-data-[icon=inline-start]:pl-2",
        icon: "size-8 pointer-coarse:size-11",
        /** A header bar's icon-only control: square at `--header-control-h`. */
        "icon-header": "size-header-control",
        "icon-xs":
          "size-6 rounded-[min(var(--radius-md),10px)] pointer-coarse:size-11 in-data-[slot=button-group]:rounded-lg [&_svg:not([class*='size-'])]:size-3",
        "icon-sm":
          "size-7 rounded-md pointer-coarse:size-11 in-data-[slot=button-group]:rounded-lg [&_svg:not([class*='size-'])]:size-3.5",
        "icon-lg": "size-9 pointer-coarse:size-11",
        /** `compact`, icon-only: a 28px square. */
        "icon-compact":
          "size-7 rounded-md pointer-coarse:size-11 [&_svg:not([class*='size-'])]:size-3.5",
      },
    },
    defaultVariants: {
      variant: "default",
      size: "default",
    },
  },
);

/**
 * `title` is the button's tooltip (`Tip`), never the browser's native one; an icon-only size with no `aria-label` also
 * takes it as its accessible name, as `title` did.
 */
function Button({
  className,
  variant = "default",
  size = "default",
  title,
  ...props
}: Omit<ButtonPrimitive.Props, "title"> &
  VariantProps<typeof buttonVariants> & { readonly title?: string | undefined }) {
  const iconOnly = typeof size === "string" && size.startsWith("icon");
  return (
    <Tip text={title}>
      <ButtonPrimitive
        data-slot="button"
        className={cn(buttonVariants({ variant, size, className }))}
        {...(iconOnly && title !== undefined && props["aria-label"] === undefined
          ? { "aria-label": title }
          : {})}
        {...props}
      />
    </Tip>
  );
}

export { Button, buttonVariants };
