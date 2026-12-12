import type { FrameSize } from "@overlord/core/artifacts/useCiting";
import { type RefObject, useEffect } from "react";

/** Reports `frame`'s size to `onResize` whenever it changes, while `seen` (a pick's tag) is defined. */
export function useFrameResize(
  frame: RefObject<HTMLIFrameElement | null>,
  seen: number | undefined,
  onResize: (size: FrameSize) => void,
): void {
  useEffect(() => {
    const el = frame.current;
    if (seen === undefined || el === null || typeof ResizeObserver === "undefined") {
      return;
    }
    const observer = new ResizeObserver(() => onResize(el.getBoundingClientRect()));
    observer.observe(el);
    return () => observer.disconnect();
  }, [frame, onResize, seen]);
}
