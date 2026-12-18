import { mergeProps } from "@base-ui/react/merge-props";
import { useRender } from "@base-ui/react/use-render";
import { cn } from "cn";

/** The kit's tones (`kit/kit.css`, `.ov-badge[data-tone]`): the badge's `variant`. */
type BadgeVariant =
  | "accent"
  | "default"
  | "destructive"
  | "ghost"
  | "info"
  | "link"
  | "ok"
  | "outline"
  | "purple"
  | "secondary"
  | "warn";

function Badge({
  className,
  variant = "default",
  shape = "square",
  font = "sans",
  render,
  ...props
}: useRender.ComponentProps<"span"> & {
  readonly variant?: BadgeVariant;
  readonly shape?: "pill" | "square";
  readonly font?: "mono" | "sans";
}) {
  const kitAttributes: Record<`data-${string}`, string> = {
    "data-font": font,
    "data-shape": shape,
    "data-tone": variant,
  };
  return useRender({
    defaultTagName: "span",
    props: mergeProps<"span">(
      {
        className: cn("ov-badge", className),
        ...kitAttributes,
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

export { Badge };

/** A badge drawn as a bracketed word, `[running]`, in its variant's text colour: a state in a table row, as a terminal prints it. */
export const BRACKET_TAG = "ov-tag";
