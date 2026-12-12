import { mergeProps } from "@base-ui/react/merge-props";
import { useRender } from "@base-ui/react/use-render";
import { cva, type VariantProps } from "class-variance-authority";
import { cn } from "cn";

const badgeVariants = cva(
  "group/badge inline-flex h-5 w-fit shrink-0 items-center justify-center gap-1 overflow-hidden rounded-sm border border-transparent px-1.5 text-2xs leading-none font-medium tracking-[0.01em] whitespace-nowrap transition-all focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50 has-data-[icon=inline-end]:pr-1.5 has-data-[icon=inline-start]:pl-1.5 aria-invalid:border-destructive aria-invalid:ring-destructive/20 dark:aria-invalid:ring-destructive/40 [&>svg]:pointer-events-none [&>svg]:size-[0.6875rem]! [&>svg]:stroke-2",
  {
    variants: {
      variant: {
        default: "bg-primary text-primary-foreground [a]:hover:bg-primary/80",
        secondary: "bg-secondary text-muted-foreground [a]:hover:bg-secondary/80",
        destructive:
          "border-destructive-border bg-destructive-soft text-destructive focus-visible:ring-destructive/20 [a]:hover:bg-destructive-border",
        outline:
          "border-border text-muted-foreground [a]:hover:bg-muted [a]:hover:text-muted-foreground",
        ghost: "text-subtle-foreground hover:bg-muted hover:text-muted-foreground",
        link: "text-primary underline-offset-4 hover:underline",
        accent: "border-accent-border bg-accent text-accent-foreground",
        ok: "border-ok-border bg-ok-soft text-ok",
        warn: "border-warn-border bg-warn-soft text-warn",
        info: "border-info-border bg-info-soft text-info",
        purple: "border-purple-border bg-purple-soft text-purple",
      },
      shape: {
        pill: "rounded-full",
        square: "",
      },
      font: {
        sans: "",
        mono: "font-mono tracking-[-0.01em]",
      },
    },
    defaultVariants: {
      variant: "default",
      shape: "square",
      font: "sans",
    },
  },
);

function Badge({
  className,
  variant = "default",
  shape = "square",
  font = "sans",
  render,
  ...props
}: useRender.ComponentProps<"span"> & VariantProps<typeof badgeVariants>) {
  return useRender({
    defaultTagName: "span",
    props: mergeProps<"span">(
      {
        className: cn(badgeVariants({ variant, shape, font }), className),
      },
      props,
    ),
    render,
    state: {
      slot: "badge",
      variant,
    },
  });
}

export { Badge, badgeVariants };

/** A badge drawn as a bracketed word, `[running]`, in its variant's text colour: a state in a table row, as a terminal prints it. */
export const BRACKET_TAG =
  "h-auto gap-0 border-transparent bg-transparent px-0 before:content-['['_/_''] after:content-[']'_/_'']";
