import { type PointerEvent, useRef } from "react";

/** How far a finger travels before letting go dismisses. */
const SWIPE_PX = 48;

/**
 * A touch swipe `toward` an edge that dismisses: up for the pop-up, right for the Undo bar. A mouse never swipes: its
 * buttons stay clickable, and × or Escape dismiss.
 */
export function useSwipe(
  toward: "up" | "right",
  onDismiss: () => void,
): {
  readonly onPointerDown: (event: PointerEvent<HTMLElement>) => void;
  readonly onPointerUp: (event: PointerEvent<HTMLElement>) => void;
  readonly onPointerCancel: () => void;
} {
  const from = useRef<{ x: number; y: number } | null>(null);
  return {
    onPointerCancel: () => {
      from.current = null;
    },
    onPointerDown: (event) => {
      from.current = event.pointerType === "mouse" ? null : { x: event.clientX, y: event.clientY };
    },
    onPointerUp: (event) => {
      const start = from.current;
      from.current = null;
      if (start === null) {
        return;
      }
      const travel = toward === "up" ? start.y - event.clientY : event.clientX - start.x;
      if (travel >= SWIPE_PX) {
        onDismiss();
      }
    },
  };
}
