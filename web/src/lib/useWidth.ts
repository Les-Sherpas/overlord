import { useLayoutEffect, useState } from "react";

/**
 * The width of `el`, measured after layout and kept live; null until measured and while there is no element. Takes the
 * element, not a ref object: an element attached after mount (a callback ref set late) is measured when it arrives. A
 * width is kept with the element it measured, so a new element never reads the previous one's.
 */
export function useWidth(el: HTMLElement | null): number | null {
  const [measured, setMeasured] = useState<{
    readonly el: HTMLElement;
    readonly width: number;
  } | null>(null);
  useLayoutEffect(() => {
    if (el === null) {
      return;
    }
    const measure = (): void => {
      const width = el.getBoundingClientRect().width;
      // The same width keeps the same state, so a resize that changes nothing draws nothing.
      setMeasured((prev) => (prev?.el === el && prev.width === width ? prev : { el, width }));
    };
    measure();
    // jsdom has no ResizeObserver: there the first measure stands.
    if (typeof ResizeObserver === "undefined") {
      return;
    }
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    return () => observer.disconnect();
  }, [el]);
  return measured !== null && measured.el === el ? measured.width : null;
}
