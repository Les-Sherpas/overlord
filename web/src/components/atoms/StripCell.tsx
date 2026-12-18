import { mergeProps } from "@base-ui/react/merge-props";
import { useRender } from "@base-ui/react/use-render";
import { cn } from "cn";
import type { LucideIcon } from "lucide-react";
import { SHEET_ROW, STRIP_CELL } from "@/lib/strip";

/**
 * One fact of the shell's footer strip, its `icon` then its words in tabular figures: a cell of the strip (`strip`), or
 * a row at the foot of a phone's rail sheet (`sheet`). `render` makes it the link or button it acts as.
 */
export function StripCell({
  icon: Icon,
  variant = "strip",
  className,
  render,
  children,
  ...props
}: useRender.ComponentProps<"div"> & {
  readonly icon: LucideIcon;
  readonly variant?: "strip" | "sheet";
}) {
  return useRender({
    defaultTagName: "div",
    props: mergeProps<"div">(
      {
        children: (
          <>
            <Icon aria-hidden="true" className={variant === "strip" ? "size-3.5" : undefined} />
            {children}
          </>
        ),
        className: cn(
          variant === "strip" ? cn(STRIP_CELL, "shrink-0") : SHEET_ROW,
          "tabular-nums",
          className,
        ),
      },
      props,
    ),
    render,
    state: { slot: "strip-cell", variant },
  });
}
