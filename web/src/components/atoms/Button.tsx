import { Button as ButtonPrimitive } from "@base-ui/react/button";
import { cn } from "cn";
import { withTip } from "@/components/atoms/Tooltip";

/** Every button: the house focus ring and the disabled look. */
const BASE =
  "focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring disabled:pointer-events-none disabled:opacity-50";

/**
 * Four heights, by role, each 44px under a coarse pointer, and `flush` for a button inside a line of text. DESIGN.md,
 * Buttons.
 */
const SIZE = {
  /** 24px: an action inside a table row, a chip or a line of facts. */
  inline:
    "h-6 gap-1 rounded-md px-2 text-xs pointer-coarse:h-11 pointer-coarse:min-w-11 in-data-[slot=button-group]:rounded-lg has-data-[icon=inline-end]:pr-1.5 has-data-[icon=inline-start]:pl-1.5 [&_svg:not([class*='size-'])]:size-3",
  /** 28px: a dock row, a card, a panel, the composer's bar. */
  dense:
    "h-7 gap-1.5 rounded-md px-2 text-xs pointer-coarse:h-11 pointer-coarse:min-w-11 in-data-[slot=button-group]:rounded-lg has-data-[icon=inline-end]:pr-1.5 has-data-[icon=inline-start]:pl-1.5 [&_svg:not([class*='size-'])]:size-3.5",
  /** 32px (`--header-control-h`): forms, dialogs, toolbars and every header bar. The default. */
  control:
    "h-header-control gap-1.5 px-2.5 has-data-[icon=inline-end]:pr-2 has-data-[icon=inline-start]:pl-2",
  /** 36px: a gate's or sign-in page's one call to action. */
  hero: "h-9 gap-1.5 px-2.5 pointer-coarse:h-11 has-data-[icon=inline-end]:pr-2 has-data-[icon=inline-start]:pl-2",
  /** No box: the text's own size, weight and line, for a button inside a sentence or a caption. */
  flush: "h-auto gap-1 p-0 font-normal text-[length:inherit]",
} as const;

export type ButtonSize = keyof typeof SIZE;

/** `iconOnly`: the size's square, the icon alone. */
const SQUARE: Record<ButtonSize, string> = {
  inline:
    "size-6 rounded-md pointer-coarse:size-11 in-data-[slot=button-group]:rounded-lg [&_svg:not([class*='size-'])]:size-3",
  dense:
    "size-7 rounded-md pointer-coarse:size-11 in-data-[slot=button-group]:rounded-lg [&_svg:not([class*='size-'])]:size-3.5",
  control: "size-header-control",
  hero: "size-9 pointer-coarse:size-11",
  flush: "p-0",
};

export type ButtonLook = {
  readonly variant?: ButtonVariant | undefined;
  readonly size?: ButtonSize | undefined;
  readonly iconOnly?: boolean | undefined;
  readonly className?: string | undefined;
};

/** The classes of a `Button` look, for an element that must stay itself (a link drawn as a button). */
function buttonVariants({
  variant = "default",
  size = "control",
  iconOnly = false,
  className,
}: ButtonLook = {}): string {
  if (SHAPELESS[variant]) {
    return cn(BASE, VARIANT[variant], className);
  }
  return cn(BASE, CONTROL, VARIANT[variant], iconOnly ? SQUARE[size] : SIZE[size], className);
}

/**
 * The app's one button. `variant` is what it does (DESIGN.md, Buttons), `size` where it sits, `iconOnly` squares it
 * for an icon alone. `title` is its tooltip (`Tip`), never the browser's native one; an `iconOnly` button with no
 * `aria-label` also takes it as its accessible name. `render` draws it as another element (`<a>`: pass
 * `nativeButton={false}`), as base-ui's `Button` does.
 */
function Button({
  className,
  variant = "default",
  size = "control",
  iconOnly = false,
  title,
  ...props
}: Omit<ButtonPrimitive.Props, "title" | "className"> &
  ButtonLook & { readonly title?: string | undefined }) {
  return withTip(
    title,
    <ButtonPrimitive
      data-slot="button"
      className={buttonVariants({ variant, size, iconOnly, className })}
      {...(iconOnly && title !== undefined && props["aria-label"] === undefined
        ? { "aria-label": title }
        : {})}
      {...props}
    />,
  );
}

export { Button, buttonVariants };
