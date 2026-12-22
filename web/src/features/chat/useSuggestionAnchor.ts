import type { EditorState } from "@overlord/core/chat/editor";
import { type RefObject, useCallback, useEffect, useLayoutEffect, useState } from "react";
import { caretPoint } from "./caret";
import type { SuggestionsAnchor } from "./Suggestions";

/** The completions' width (`w-90`), so they keep inside the box when the word is near its right edge. */
const POPUP_WIDTH = 360;
/** The room the completions need below the line (their `max-h-64`, and a gap) to open there rather than above. */
const POPUP_ROOM = 264;

/** Reposition an open popup at most once per frame, even when its pane and input change together. */
function watchAnchor(input: HTMLTextAreaElement, measure: () => void): () => void {
  let pending: number | null = null;
  const schedule = () => {
    if (pending === null) {
      pending = requestAnimationFrame(() => {
        pending = null;
        measure();
      });
    }
  };
  const scroll = ({ target }: Event) => {
    // Capture sees non-bubbling scrolls, including those from the suggestions and unrelated panes.
    if (
      target === document ||
      target === window ||
      (target instanceof Element && target.contains(input))
    ) {
      schedule();
    }
  };
  const observer = new ResizeObserver(schedule);
  observer.observe(input);
  window.addEventListener("scroll", scroll, { capture: true, passive: true });
  window.addEventListener("resize", schedule);
  const viewport = window.visualViewport;
  viewport?.addEventListener("resize", schedule);
  viewport?.addEventListener("scroll", schedule);
  return () => {
    observer.disconnect();
    window.removeEventListener("scroll", scroll, true);
    window.removeEventListener("resize", schedule);
    viewport?.removeEventListener("resize", schedule);
    viewport?.removeEventListener("scroll", schedule);
    if (pending !== null) {
      cancelAnimationFrame(pending);
    }
  };
}

/**
 * Where the completions open in `box`: their left edge under the word that opened them (starting at `trigger`), below
 * its line when the page has room for the whole list there, else above it. Null while `trigger` is: none are shown.
 */
export function useSuggestionAnchor(
  box: RefObject<HTMLTextAreaElement | null>,
  trigger: number | null,
  { caret, text }: EditorState,
): SuggestionsAnchor | null {
  const [anchor, setAnchor] = useState<SuggestionsAnchor | null>(null);
  const measure = useCallback(() => {
    const input = box.current;
    if (trigger === null || input === null) {
      setAnchor(null);
      return;
    }
    const point = caretPoint(input, trigger);
    const left = Math.max(0, Math.min(point.left, input.clientWidth - POPUP_WIDTH));
    const lineBottom = input.getBoundingClientRect().top + point.top + point.height;
    const viewport = window.visualViewport;
    const visibleBottom =
      viewport === null || viewport === undefined
        ? window.innerHeight
        : viewport.offsetTop + viewport.height;
    if (visibleBottom - lineBottom >= POPUP_ROOM) {
      const top = point.top + point.height + 4;
      setAnchor((was) =>
        was?.left === left && "top" in was && was.top === top ? was : { left, top },
      );
    } else {
      const bottom = input.offsetHeight - point.top + 4;
      setAnchor((was) =>
        was?.left === left && "bottom" in was && was.bottom === bottom ? was : { bottom, left },
      );
    }
  }, [box, trigger]);

  // A text edit or selection can move the trigger to another rendered line.
  // biome-ignore lint/correctness/useExhaustiveDependencies: text and caret invalidate the DOM measurement.
  useLayoutEffect(measure, [measure, text, caret]);

  useEffect(() => {
    const input = box.current;
    return trigger === null || input === null ? undefined : watchAnchor(input, measure);
  }, [box, measure, trigger]);
  return anchor;
}
