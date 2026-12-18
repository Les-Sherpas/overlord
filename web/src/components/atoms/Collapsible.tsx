"use client";

import { Collapsible as CollapsiblePrimitive } from "@base-ui/react/collapsible";
import { cn } from "cn";
import { useReducedMotion } from "@/lib/motion";

function Collapsible({ ...props }: CollapsiblePrimitive.Root.Props) {
  return <CollapsiblePrimitive.Root data-slot="collapsible" {...props} />;
}

function CollapsibleTrigger({ ...props }: CollapsiblePrimitive.Trigger.Props) {
  return <CollapsiblePrimitive.Trigger data-slot="collapsible-trigger" {...props} />;
}

/**
 * The one fold: the panel grows from nothing to its height and fades in, and back, in the house duration and easing.
 * Base UI measures the height into `--collapsible-panel-height` and marks the first and last frames. For a reader who
 * asked for less motion it opens and closes at once. Spacing between the trigger and the content belongs inside, so
 * it folds with it.
 */
function CollapsibleContent({ className, ...props }: CollapsiblePrimitive.Panel.Props) {
  const still = useReducedMotion();
  return (
    <CollapsiblePrimitive.Panel
      data-slot="collapsible-content"
      className={cn(
        "h-(--collapsible-panel-height) overflow-hidden transition-[height,opacity] duration-(--motion-duration) ease-out data-ending-style:h-0 data-ending-style:opacity-0 data-starting-style:h-0 data-starting-style:opacity-0",
        className,
      )}
      {...props}
      style={still ? { transitionDuration: "0s" } : undefined}
    />
  );
}

export { Collapsible, CollapsibleContent, CollapsibleTrigger };
