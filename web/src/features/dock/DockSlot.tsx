import { MOTION_DURATION_S, MOTION_EASE_MOVE, MOTION_SLOW_S } from "@overlord/core/tokens/motion";
import { cn } from "cn";
import { m, PresenceContext, useIsPresent, useMotionValue } from "motion/react";
import { type ReactNode, useContext, useLayoutEffect, useState } from "react";
import { useReducedMotion } from "@/lib/motion";

/**
 * The right dock's place beside any page. Travelling, it floats over the list's
 * right edge and slides (240 ms in, 150 ms out, `--ease-move`), a transform the compositor draws alone; at rest it
 * docks and the list narrows once. Narrowing a 150-row table frame by frame cost 50 to 80 ms a frame, so the list
 * never moves with it. A panel open at the page's first draw starts docked. Readers dock immediately and fade in place
 * so their controls never slide out from under a press, even if a reader takes over a dock already sliding in.
 */
export function DockSlot({
  children,
  className,
  stationary,
}: {
  readonly stationary: boolean;
  readonly children: ReactNode;
  /** Extra classes on the slot, over its own (the right dock's Full screen takes the whole row). */
  readonly className?: string | undefined;
}) {
  const present = useIsPresent();
  const firstDraw = useContext(PresenceContext)?.initial === false;
  const [docked, setDocked] = useState(firstDraw || stationary);
  // A reader can be the column's first draw after an automatic fold; AnimatePresence skips that entry.
  const [fadeOnMount] = useState(stationary);
  const x = useMotionValue<number | string>(0);
  const reduced = useReducedMotion();
  useLayoutEffect(() => {
    if (stationary) {
      x.jump(0);
      setDocked(true);
    }
  }, [stationary, x]);
  return (
    <m.div
      animate={{ x: 0 }}
      className={cn(
        "flex h-full shrink-0",
        present && (docked || stationary)
          ? "relative"
          : "absolute inset-y-0 right-0 z-float shadow-lg",
        fadeOnMount && "animate-in duration-(--motion-duration) ease-out fade-in-0",
        className,
      )}
      exit={{
        transition: { duration: reduced ? 0 : MOTION_DURATION_S, ease: MOTION_EASE_MOVE },
        x: "100%",
      }}
      initial={stationary ? false : { x: "100%" }}
      onAnimationComplete={() => {
        if (present) {
          setDocked(true);
        }
      }}
      style={{ x }}
      transition={{
        duration: reduced || stationary ? 0 : MOTION_SLOW_S,
        ease: MOTION_EASE_MOVE,
      }}
    >
      {children}
    </m.div>
  );
}
