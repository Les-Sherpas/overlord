import { mergeProps } from "@base-ui/react/merge-props";
import { useRender } from "@base-ui/react/use-render";
import { cn } from "cn";
import { Tip } from "@/components/atoms/Tooltip";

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
  title,
  ...props
}: Omit<useRender.ComponentProps<"span">, "title"> & {
  /** The badge's tooltip (`Tip`), never the browser's native one. */
  readonly title?: string | undefined;
  readonly variant?: BadgeVariant;
  readonly shape?: "pill" | "square";
  readonly font?: "mono" | "sans";
}) {
  const kitAttributes: Record<`data-${string}`, string> = {
    "data-font": font,
    "data-shape": shape,
    "data-tone": variant,
  };
  const badge = useRender({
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
  return <Tip text={title}>{badge}</Tip>;
}

export { Badge };

/** A badge drawn as a bracketed word, `[running]`, in its variant's text colour: a state in a table row, as a terminal prints it. */
export const BRACKET_TAG = "ov-tag";
