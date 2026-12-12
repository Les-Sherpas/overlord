import { type RefObject, useEffect, useLayoutEffect } from "react";

/** `field` as tall as its text, which its CSS `max-height` caps: past it, the text scrolls inside. */
function fitToText(field: HTMLTextAreaElement): void {
  field.style.height = "auto";
  field.style.height = `${field.scrollHeight}px`;
}

/**
 * Grows the textarea `box` with `text` and shrinks it back as text goes; again when its width changes, since the text
 * then wraps on more or fewer lines.
 */
export function useGrowingBox(box: RefObject<HTMLTextAreaElement | null>, text: string): void {
  // biome-ignore lint/correctness/useExhaustiveDependencies: `text` is what changes the height to fit.
  useLayoutEffect(() => {
    if (box.current !== null) {
      fitToText(box.current);
    }
  }, [box, text]);

  useEffect(() => {
    const field = box.current;
    // jsdom has no ResizeObserver: there the height follows the text alone.
    if (field === null || typeof ResizeObserver === "undefined") {
      return;
    }
    let width = field.clientWidth;
    const observer = new ResizeObserver(() => {
      if (field.clientWidth !== width) {
        width = field.clientWidth;
        fitToText(field);
      }
    });
    observer.observe(field);
    return () => observer.disconnect();
  }, [box]);
}
