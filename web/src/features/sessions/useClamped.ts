import { type RefObject, useLayoutEffect, useState } from "react";

/**
 * Whether the element is cut by its line clamp: its content is taller than the box. Read again when `text` changes, so
 * a toggle shows only where there is more to read.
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
    if (el !== null && !open) {
      setClamped(el.scrollHeight > el.clientHeight + 1);
    }
  }, [ref, text, open]);
  return clamped;
}
