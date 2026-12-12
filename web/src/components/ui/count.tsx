import NumberFlow, { useIsSupported } from "@number-flow/react";
import { MOTION_DURATION_S, MOTION_EASE } from "@overlord/core/tokens/motion";
import { cn } from "cn";
import { useState } from "react";
import { useReducedMotion } from "@/lib/motion";

const EASING = `cubic-bezier(${MOTION_EASE.join(", ")})`;
const DURATION = MOTION_DURATION_S * 1000;
const ROLL = { duration: DURATION, easing: EASING };

/**
 * A discrete count whose digits roll up as it grows and down as it shrinks, in the house motion's time. It animates
 * only a change of a mounted count, never its first draw. For a reader who asked for less motion the digits do not
 * roll: the new number fades in place. A browser that cannot run the roll draws plain text. Never for an age or a timer:
 * those tick, and a rolling counter would never sit still.
 */
export function Count({
  value,
  className,
}: {
  readonly value: number;
  readonly className?: string;
}) {
  const reduced = useReducedMotion();
  if (!useIsSupported()) {
    return <span className={cn("tabular-nums", className)}>{value}</span>;
  }
  if (reduced) {
    return <FadingCount className={className} value={value} />;
  }
  return (
    <NumberFlow
      className={className}
      respectMotionPreference={false}
      spinTiming={ROLL}
      transformTiming={ROLL}
      value={value}
    />
  );
}

/** The number, replaced by one that fades in once the count has changed; the first draw is plain. */
function FadingCount({
  value,
  className,
}: {
  readonly value: number;
  readonly className?: string | undefined;
}) {
  const [seen, setSeen] = useState({ changed: false, value });
  if (seen.value !== value) {
    setSeen({ changed: true, value });
  }
  return (
    <span
      className={cn(
        "tabular-nums",
        seen.changed &&
          "transition-opacity duration-(--motion-duration) ease-out starting:opacity-0",
        className,
      )}
      key={value}
    >
      {value}
    </span>
  );
}
