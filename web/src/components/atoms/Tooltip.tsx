/**
 * The panel's one tooltip: every hover or focus label in `web/src` is drawn here, in the theme's popover colours
 * (`--popover`, `--popover-foreground`, `--border`), its radius scale and the UI face and text size, so it follows dark,
 * light and every colour theme (which redraws those properties). `tooltipGuard.test.ts` refuses a tooltip drawn
 * anywhere else: a native `title`, a hand-made `role="tooltip"` box, Base UI's tooltip imported directly.
 *
 * - `Tip`: a label on one element, the usual case (`<Tip text="Copy path"><Button …/></Tip>`).
 * - `Tooltip` + `TooltipTrigger` + `TooltipContent`: the parts, for a trigger or a body `Tip` cannot express.
 * - `TooltipAt`: a label drawn at a point of its positioned frame, for a mark that is no element (a chip in a textarea).
 */
import { Tooltip as TooltipPrimitive } from "@base-ui/react/tooltip";
import { cn } from "cn";
import {
  type CSSProperties,
  type ReactElement,
  type ReactNode,
  useEffect,
  useRef,
  useState,
} from "react";

/**
 * The bubble: elevation 2 (DESIGN.md, Elevation & Depth), 12px UI text wrapping inside the narrower of 20rem and the
 * room the viewport leaves (`--available-width`, set by Base UI's positioner; unset in `TooltipAt`, which sets its own).
 */
const BUBBLE =
  "w-max max-w-[min(var(--container-xs),var(--available-width,var(--container-xs)))] rounded-md border border-border bg-popover px-2 py-1 text-left text-xs font-normal whitespace-pre-line text-popover-foreground [overflow-wrap:anywhere] shadow-md";

/** The arrow: a square of the bubble's fill turned 45°, bordered on its two outer sides, half of it under the bubble. */
const ARROW =
  "size-2 rotate-45 border-border bg-popover data-[side=bottom]:-top-1 data-[side=bottom]:border-t data-[side=bottom]:border-l data-[side=inline-end]:-left-1 data-[side=inline-end]:border-b data-[side=inline-end]:border-l data-[side=inline-start]:-right-1 data-[side=inline-start]:border-t data-[side=inline-start]:border-r data-[side=left]:-right-1 data-[side=left]:border-t data-[side=left]:border-r data-[side=right]:-left-1 data-[side=right]:border-b data-[side=right]:border-l data-[side=top]:-bottom-1 data-[side=top]:border-r data-[side=top]:border-b";

function TooltipProvider({ delay = 0, ...props }: TooltipPrimitive.Provider.Props) {
  return <TooltipPrimitive.Provider data-slot="tooltip-provider" delay={delay} {...props} />;
}

/**
 * Escape closes the tooltip and still reaches the layer under it: a dialog whose focused Close button shows its tooltip
 * closes on the first Escape, as it would with no tooltip.
 */
function Tooltip({ onOpenChange, ...props }: TooltipPrimitive.Root.Props) {
  return (
    <TooltipPrimitive.Root
      data-slot="tooltip"
      onOpenChange={(open, details) => {
        if (details.reason === "escape-key") {
          details.allowPropagation();
        }
        onOpenChange?.(open, details);
      }}
      {...props}
    />
  );
}

function TooltipTrigger({ ...props }: TooltipPrimitive.Trigger.Props) {
  return <TooltipPrimitive.Trigger data-slot="tooltip-trigger" {...props} />;
}

/** The bubble, portaled at `z-overlay`: over the page, the docked panels and the right zone. */
function TooltipContent({
  className,
  side = "top",
  sideOffset = 6,
  align = "center",
  alignOffset = 0,
  children,
  ...props
}: TooltipPrimitive.Popup.Props &
  Pick<TooltipPrimitive.Positioner.Props, "align" | "alignOffset" | "side" | "sideOffset">) {
  return (
    <TooltipPrimitive.Portal>
      <TooltipPrimitive.Positioner
        align={align}
        alignOffset={alignOffset}
        className="isolate z-overlay"
        collisionPadding={8}
        side={side}
        sideOffset={sideOffset}
      >
        <TooltipPrimitive.Popup
          data-slot="tooltip-content"
          role="tooltip"
          className={cn(
            BUBBLE,
            "origin-(--transform-origin) data-open:animate-in data-open:fade-in-0 data-open:zoom-in-95 data-closed:animate-out data-closed:fade-out-0 data-closed:zoom-out-95 data-[state=delayed-open]:animate-in data-[state=delayed-open]:fade-in-0 data-[state=delayed-open]:zoom-in-95 **:data-[slot=kbd]:rounded-sm",
            className,
          )}
          {...props}
        >
          {children}
          <TooltipPrimitive.Arrow className={ARROW} />
        </TooltipPrimitive.Popup>
      </TooltipPrimitive.Positioner>
    </TooltipPrimitive.Portal>
  );
}

/** How long a `slow` tip waits, on hover and on focus alike: long enough to stay out of a menu's way. */
const SLOW_TIP_MS = 1000;

/**
 * `children` with `text` as its tooltip, opened after the provider's hover delay (at once on keyboard focus). `slow`
 * waits `SLOW_TIP_MS` on focus too, for entries a menu highlights by focusing them; `hidden` keeps it closed (an entry
 * whose own windows are open beside it). No `text` leaves it inert (same tree, so a tip that appears later does not remount `children`). `children` must take a ref and spread the
 * props it is given onto its element (every design-system control and DOM element does).
 */
function Tip({
  text,
  side = "top",
  align = "center",
  slow = false,
  hidden = false,
  children,
}: {
  readonly text: ReactNode;
  readonly side?: TooltipPrimitive.Positioner.Props["side"];
  readonly align?: TooltipPrimitive.Positioner.Props["align"];
  readonly slow?: boolean;
  readonly hidden?: boolean;
  readonly children: ReactElement;
}) {
  const [shown, show] = useState(false);
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  useEffect(() => () => clearTimeout(timer.current), []);
  const empty = text === undefined || text === null || text === "";
  const control = slow
    ? {
        onOpenChange: (open: boolean) => {
          clearTimeout(timer.current);
          if (open) {
            timer.current = setTimeout(() => show(true), SLOW_TIP_MS);
          } else {
            show(false);
          }
        },
        open: shown && !hidden,
      }
    : hidden
      ? { open: false }
      : {};
  return (
    <Tooltip disabled={empty} {...control}>
      <TooltipTrigger delay={slow ? 0 : undefined} render={children} />
      <TooltipContent align={align} side={side}>
        {text}
      </TooltipContent>
    </Tooltip>
  );
}

/**
 * `element` with `title` as its tooltip, or alone when there is none: how `Button`, `Badge`, `StatusDot` and `Age` take
 * their `title`, so the many of them in a table that carry none mount no tooltip root.
 */
function withTip(title: string | undefined, element: ReactElement): ReactElement {
  return title === undefined ? element : <Tip text={title}>{element}</Tip>;
}

/**
 * A tooltip drawn at the point `at` of its nearest positioned ancestor, at `z-pane-popover` (DESIGN.md, Layers): for a
 * mark that is no element, such as a chip drawn over a textarea or a section of the chat's minimap. `side` "top" draws it
 * above the point, never past the frame's right edge; "right" draws it beside the point, vertically centred on it. `id`
 * is what the described control names in `aria-describedby`.
 */
function TooltipAt({
  at,
  side = "top",
  children,
  id,
}: {
  readonly at: { readonly left: number; readonly top: number };
  readonly side?: "right" | "top";
  readonly children: ReactNode;
  readonly id?: string;
}) {
  const frame: CSSProperties = {
    left: at.left,
    maxWidth:
      side === "top"
        ? `min(var(--container-xs), max(4rem, calc(100% - ${Math.max(0, at.left)}px)))`
        : "var(--container-xs)",
    top: at.top,
  };
  return (
    <div
      className={cn(
        BUBBLE,
        "pointer-events-none absolute z-pane-popover",
        side === "top" ? "-translate-y-[calc(100%+0.375rem)]" : "translate-x-1.5 -translate-y-1/2",
      )}
      data-slot="tooltip-content"
      id={id}
      role="tooltip"
      style={frame}
    >
      {children}
      <span
        aria-hidden="true"
        className={cn(ARROW, "absolute", side === "top" ? "left-2" : "top-1/2 -mt-1")}
        data-side={side}
      />
    </div>
  );
}

export { Tip, Tooltip, TooltipAt, TooltipContent, TooltipProvider, TooltipTrigger, withTip };
