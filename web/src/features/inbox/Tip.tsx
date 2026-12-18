import { type ReactElement, useEffect, useRef, useState } from "react";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/atoms/Tooltip";

/** How long an entry is hovered or focused before its explanation shows: long enough to stay out of the way. */
const TIP_DELAY_MS = 1000;

/**
 * An entry with its explanation, beside it, `TIP_DELAY_MS` after it is hovered or focused. A menu highlights an entry
 * by focusing it and a tooltip opens at once on focus, so the delay is kept here, for both. `hidden` keeps it closed
 * (Postpone's, while its windows are open beside it).
 */
export function Tip({
  text,
  hidden = false,
  side = "left",
  children,
}: {
  readonly text: string;
  readonly hidden?: boolean;
  readonly side?: "left" | "top";
  readonly children: ReactElement;
}) {
  const [shown, show] = useState(false);
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  useEffect(() => () => clearTimeout(timer.current), []);
  return (
    <Tooltip
      onOpenChange={(open) => {
        clearTimeout(timer.current);
        if (open) timer.current = setTimeout(() => show(true), TIP_DELAY_MS);
        else show(false);
      }}
      open={shown && !hidden}
    >
      <TooltipTrigger delay={0} render={children} />
      <TooltipContent className="max-w-64" side={side}>
        {text}
      </TooltipContent>
    </Tooltip>
  );
}
