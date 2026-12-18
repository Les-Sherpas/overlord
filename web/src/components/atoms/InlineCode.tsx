import { cva, type VariantProps } from "class-variance-authority";
import { cn } from "cn";

const inlineCodeVariants = cva("font-mono [overflow-wrap:anywhere]", {
  defaultVariants: { variant: "ui" },
  variants: {
    variant: {
      prose: "rounded-[0.25em] bg-prose-code px-[0.3em] py-[0.1em] text-[0.875em]",
      ui: "rounded-sm bg-muted px-1 py-px text-[0.92em] text-foreground",
    },
  },
});

/**
 * Code inside a sentence. `ui` is the chip in interface text (settings, empty states); `prose` is the em-sized chip of
 * rendered Markdown, which follows the reading size.
 */
export function InlineCode({
  className,
  variant,
  ...props
}: React.ComponentProps<"code"> & VariantProps<typeof inlineCodeVariants>) {
  return (
    <code
      className={cn(inlineCodeVariants({ variant }), className)}
      data-slot="inline-code"
      {...props}
    />
  );
}
