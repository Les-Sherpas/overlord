import { type RefObject, useLayoutEffect, useState } from "react";

/**
 * Whether the element is cut by its line clamp: its content is taller than the box. Recheck when text or its box
 * changes, so narrowing the pane can reveal the toggle without new content.
 */
export function useClamped(
  ref: RefObject<HTMLElement | null>,
  text: string,
  open: boolean,
): boolean {
  const [clamped, setClamped] = useState(false);
  // biome-ignore lint/correctness/useExhaustiveDependencies: `text` re-measures a changed content; `open` holds the last reading.
  useLayoutEffect(() => {
    const el = ref.current;
    if (el === null || open) {
      return;
    }
    const measure = () => setClamped(el.scrollHeight > el.clientHeight + 1);
    measure();
    if (typeof ResizeObserver === "undefined") {
      return;
    }
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    return () => observer.disconnect();
  }, [ref, text, open]);
  return clamped;
}
