import type { EditorState } from "@overlord/core/chat/editor";
import { type RefObject, useLayoutEffect, useState } from "react";
import { caretPoint } from "./caret";
import type { SuggestionsAnchor } from "./Suggestions";

/** The completions' width (`w-90`), so they keep inside the box when the word is near its right edge. */
const POPUP_WIDTH = 360;
/** The room the completions need below the line (their `max-h-64`, and a gap) to open there rather than above. */
const POPUP_ROOM = 264;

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
  // biome-ignore lint/correctness/useExhaustiveDependencies: measured again whenever the text or its wrap may move.
  useLayoutEffect(() => {
    const input = box.current;
    if (trigger === null || input === null) {
      setAnchor(null);
      return;
    }
    const point = caretPoint(input, trigger);
    const left = Math.max(0, Math.min(point.left, input.clientWidth - POPUP_WIDTH));
    const lineBottom = input.getBoundingClientRect().top + point.top + point.height;
    setAnchor(
      window.innerHeight - lineBottom >= POPUP_ROOM
        ? { left, top: point.top + point.height + 4 }
        : { bottom: input.offsetHeight - point.top + 4, left },
    );
  }, [box, trigger, text, caret]);
  return anchor;
}
