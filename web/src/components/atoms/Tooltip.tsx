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
