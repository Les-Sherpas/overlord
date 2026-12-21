import { Button as ButtonPrimitive } from "@base-ui/react/button";
import { cn } from "cn";
import { withTip } from "@/components/atoms/Tooltip";

/** Every button: the house focus ring and the disabled look. */
const BASE =
  "focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring disabled:pointer-events-none disabled:opacity-50";

/** A boxed control (every variant but `row` and `bare`): bordered box, centred label, 1px press, sized icon. */
const CONTROL =
  "group/button inline-flex shrink-0 items-center justify-center rounded-lg border border-transparent bg-clip-padding text-sm font-medium whitespace-nowrap transition-all select-none active:not-aria-[haspopup]:translate-y-px aria-invalid:border-destructive aria-invalid:ring-3 aria-invalid:ring-destructive/20 dark:aria-invalid:ring-destructive/40 [&_svg]:pointer-events-none [&_svg]:shrink-0 [&_svg:not([class*='size-'])]:size-4";

const VARIANT = {
  /** The one main action of a view: the primary fill. */
  default: "border-primary bg-primary text-primary-foreground hover:bg-primary/90",
  /** A second action beside the main one. */
  outline:
    "border-border bg-card text-foreground hover:border-border-strong hover:bg-muted aria-expanded:bg-muted aria-expanded:text-foreground",
  secondary:
    "border-border bg-secondary text-secondary-foreground hover:bg-surface-3 aria-expanded:bg-secondary aria-expanded:text-secondary-foreground",
  /** A quiet action in a dense row: bordered, muted text (DESIGN.md, Buttons). */
  ghost:
    "border-border bg-card text-muted-foreground hover:bg-muted hover:text-foreground aria-expanded:bg-muted aria-expanded:text-foreground",
  destructive:
    "border-destructive-border bg-destructive-soft text-destructive hover:bg-destructive-border focus-visible:border-destructive/40 focus-visible:ring-destructive/20",
  /** Borderless and transparent, muted text: an action that must not read as a box (a tab's ×, a filter pill, "Jump to start"). Pressed, the accent fill. */
  quiet:
    "text-muted-foreground hover:bg-muted hover:text-foreground aria-pressed:bg-accent aria-pressed:font-semibold aria-pressed:text-accent-foreground",
  /** A text action in a line of muted text (Show all, Reset, More): underlined on hover, no box. */
  subtle: "text-muted-foreground underline-offset-4 hover:text-foreground hover:underline",
  /** An action that reads as inline text, in the accent. */
  link: "h-auto px-0 text-primary underline-offset-4 hover:underline",
  /** A whole row of a list (a nav item, a revision, a message to rewind to): left-aligned, wrapping, muted hover fill; the row lays out its own content. */
  row: "flex w-full min-w-0 cursor-pointer items-center text-left hover:bg-muted focus-visible:outline-offset-[-2px]",
  /** No look of its own: a focusable trigger whose look is another component's (a Badge, a strip cell, a chip, a meter). */
  bare: "",
} as const;

export type ButtonVariant = keyof typeof VARIANT;

/** The variants that are not a box: no size, no control base. */
const SHAPELESS: Record<ButtonVariant, boolean> = {
  default: false,
  outline: false,
  secondary: false,
  ghost: false,
  destructive: false,
  quiet: false,
  subtle: false,
  link: false,
  row: true,
  bare: true,
};

/** A text button: no border, no padding, no press shift; the line's own size and weight. */
const FLUSH =
  "h-auto gap-1 border-0 p-0 font-normal text-[length:inherit] active:not-aria-[haspopup]:translate-y-0";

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
  flush: FLUSH,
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
  flush: FLUSH,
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
