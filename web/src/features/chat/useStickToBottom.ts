import { followsAfterScroll } from "@overlord/core/chat/stickToBottom";
import { type RefObject, useCallback, useLayoutEffect, useRef, useState } from "react";

/**
 * Keeps the `view` scroller on its end while it follows (the rule is `@overlord/core/chat/stickToBottom`): on mount, and
 * whenever the view or its `content` changes size (a streamed token, a row opening, an image or diagram laying out, the
 * window or a pane resizing). A ResizeObserver runs after layout and before paint, so the end never shows late and
 * drifts. `away` is true while the user reads above the end; `scrollToEnd` goes back to it and follows again.
 */
export function useStickToBottom(
  view: RefObject<HTMLElement | null>,
  content: RefObject<HTMLElement | null>,
): { readonly away: boolean; readonly scrollToEnd: (behavior?: ScrollBehavior) => void } {
  const following = useRef(true);
  // The view's height at the last scroll or pin: a scroll that comes with a new height is the layout moving the view.
  const lastHeight = useRef(0);
  const lastTop = useRef(0);
  const [away, setAway] = useState(false);
  const follow = useCallback((next: boolean) => {
    following.current = next;
    setAway(!next);
  }, []);
  const pin = useCallback(() => {
    const el = view.current;
    if (el !== null) {
      el.scrollTop = el.scrollHeight;
      lastTop.current = el.scrollTop;
      lastHeight.current = el.clientHeight;
    }
  }, [view]);
  const scrollToEnd = useCallback(
    (behavior: ScrollBehavior = "auto") => {
      follow(true);
      const el = view.current;
      if (el !== null && behavior === "smooth") {
        el.scrollTo({ behavior, top: el.scrollHeight });
      } else {
        pin();
      }
    },
    [follow, pin, view],
  );
  useLayoutEffect(() => {
    const el = view.current;
    const rows = content.current;
    if (el === null || rows === null) {
      return;
    }
    pin();
    const onScroll = () => {
      // The view got shorter or taller (a band opened under it, the keyboard, a rotation): the browser keeps its
      // offset or nudges it by a pixel, and neither is the reader leaving the end. The resize observer pins it.
      const resized = el.clientHeight !== lastHeight.current;
      lastHeight.current = el.clientHeight;
      const next = resized
        ? following.current
        : followsAfterScroll(following.current, lastTop.current, el);
      lastTop.current = el.scrollTop;
      if (next !== following.current) {
        follow(next);
      }
    };
    el.addEventListener("scroll", onScroll, { passive: true });
    // jsdom has none.
    const sizes =
      typeof ResizeObserver === "undefined"
        ? null
        : new ResizeObserver(() => {
            if (following.current) {
              pin();
            }
          });
    sizes?.observe(el);
    sizes?.observe(rows);
    return () => {
      el.removeEventListener("scroll", onScroll);
      sizes?.disconnect();
    };
  }, [content, follow, pin, view]);
  return { away, scrollToEnd };
}
