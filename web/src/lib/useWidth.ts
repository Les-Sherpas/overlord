import { useLayoutEffect, useState } from "react";

/**
 * The width of `el`, measured after layout and kept live; null until measured and while there is no element. Takes the
 * element, not a ref object: an element attached after mount (a callback ref set late) is measured when it arrives.
 */
export function useWidth(el: HTMLElement | null): number | null {
  const [width, setWidth] = useState<number | null>(null);
  useLayoutEffect(() => {
    if (el === null) {
      setWidth(null);
      return;
    }
    const measure = (): void => setWidth(el.getBoundingClientRect().width);
    measure();
    // jsdom has no ResizeObserver: there the first measure stands.
    if (typeof ResizeObserver === "undefined") {
      return;
    }
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    return () => observer.disconnect();
  }, [el]);
  return width;
}
