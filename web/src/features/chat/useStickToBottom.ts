import {
  distanceFromBottom,
  followsAfterScroll,
  STICK_THRESHOLD,
} from "@overlord/core/chat/stickToBottom";
import { type RefObject, useCallback, useLayoutEffect, useRef, useState } from "react";

/**
 * How long after the user's last scroll input a scroll of the log is theirs: the browser starts moving the view within a
 * frame or two of a wheel turn, a key or a click that scrolls it, smoothly or not.
 */
const USER_SCROLL_MS = 250;

/** When the user last moved each log up, from its own input or from a control that scrolls it (`userScrolls`). */
const userScrolledAt = new WeakMap<HTMLElement, number>();

/** The keys that scroll a focused log up. */
const UP_KEYS = new Set(["ArrowUp", "PageUp", "Home"]);

/**
 * Records that the user is moving `log` away from its end, from its own input or from a control outside it (the minimap,
 * the navigator, a cited message, the way back to a reply's start): the scrolls within `USER_SCROLL_MS` may take it off
 * its end. No other scroll does.
 */
export function userScrolls(log: HTMLElement): void {
  userScrolledAt.set(log, performance.now());
}

/**
 * Listens for the reader leaving the end of `el`, each as `userScrolls(el)`: a wheel turn up, a key that goes up, focus
 * moving inside, a touch, a drag across the rows, a press on the view's own scrollbar. `byUser` says whether the reader
 * moved the view just now or holds its scrollbar; `stop` removes every listener.
 */
function watchUserScroll(el: HTMLElement): { byUser: () => boolean; stop: () => void } {
  // The pointer is down on the view's own scrollbar.
  let held = false;
  // A wheel turn or a key down cannot leave the end, and it lands in the frame where the browser may nudge the view up
  // a pixel as rows lay out: only the way up counts.
  const onWheel = (event: WheelEvent) => {
    // A pinch zooms the page, it does not scroll the log.
    if (event.deltaY < 0 && !event.ctrlKey) {
      userScrolls(el);
    }
  };
  const onTouch = () => userScrolls(el);
  const onKey = (event: KeyboardEvent) => {
    // Keys typed into a field (an ask's answer) move its caret, not the log.
    const field =
      event.target instanceof HTMLElement &&
      (event.target.isContentEditable || event.target.matches("input, textarea, select"));
    const up = UP_KEYS.has(event.key) || (event.key === " " && event.shiftKey);
    if (up && !field) {
      userScrolls(el);
    }
  };
  // Focus moving inside the log (Tab, an ask's invalid field) scrolls the focused row into view, for the user.
  const onFocus = () => userScrolls(el);
  const onPointerDown = (event: PointerEvent) => {
    // On the view itself, not a row: its scrollbar.
    if (event.target === el) {
      held = true;
      userScrolls(el);
    }
  };
  // A drag across the rows selects text, and the browser scrolls the log under it.
  const onPointerMove = (event: PointerEvent) => {
    if (event.buttons !== 0) {
      userScrolls(el);
    }
  };
  const onPointerUp = () => {
    held = false;
  };
  el.addEventListener("wheel", onWheel, { passive: true });
  el.addEventListener("touchstart", onTouch, { passive: true });
  el.addEventListener("touchmove", onTouch, { passive: true });
  el.addEventListener("keydown", onKey);
  el.addEventListener("focusin", onFocus);
  el.addEventListener("pointerdown", onPointerDown);
  el.addEventListener("pointermove", onPointerMove);
  // Released anywhere: a scrollbar drag ends outside the view as often as in it.
  document.addEventListener("pointerup", onPointerUp);
  document.addEventListener("pointercancel", onPointerUp);
  return {
    byUser: () =>
      held ||
      performance.now() - (userScrolledAt.get(el) ?? Number.NEGATIVE_INFINITY) < USER_SCROLL_MS,
    stop: () => {
      el.removeEventListener("wheel", onWheel);
      el.removeEventListener("touchstart", onTouch);
      el.removeEventListener("touchmove", onTouch);
      el.removeEventListener("keydown", onKey);
      el.removeEventListener("focusin", onFocus);
      el.removeEventListener("pointerdown", onPointerDown);
      el.removeEventListener("pointermove", onPointerMove);
      document.removeEventListener("pointerup", onPointerUp);
      document.removeEventListener("pointercancel", onPointerUp);
    },
  };
}

/**
 * Keeps the `view` scroller on its end while it follows (the rule is `@overlord/core/chat/stickToBottom`): on mount, and
 * whenever the view or its `content` changes size (a streamed token, a row opening, an image or diagram laying out, the
 * window or a pane resizing, a page of history landing above). A ResizeObserver runs after layout and before paint, so
 * the end never shows late and drifts. Only the user leaves the end: a wheel turn, a touch, a key or a scrollbar or
 * selection drag on the view, or a control that says so (`userScrolls`); any other scroll that takes the view off its end
 * while it follows is put back. `away` is true while the user reads above the end; `scrollToEnd` goes back to it and
 * follows again; `following` reads the state as it is now, between renders. `place.top` says where the view was when
 * the reader last left it: a mount with an offset opens there, off its end; without one it opens on the end. It is read
 * as the log mounts, after any log it replaces in the same commit unmounted and kept its own (a route change renders
 * the new page before the old one leaves). Unmounting hands `place.keep` the offset, or null while the view followed
 * its end.
 */
export function useStickToBottom(
  view: RefObject<HTMLElement | null>,
  content: RefObject<HTMLElement | null>,
  place?: { readonly top: () => number | null; readonly keep: (top: number | null) => void },
): {
  readonly away: boolean;
  readonly following: () => boolean;
  readonly scrollToEnd: (behavior?: ScrollBehavior) => void;
} {
  // Read once, at mount: the place the view opens at, and where it reports the one it leaves.
  const opened = useRef(place);
  const followingNow = useRef(true);
  // The view's height at the last scroll or pin: a scroll that comes with a new height is the layout moving the view.
  const lastHeight = useRef(0);
  const lastTop = useRef(0);
  // A smooth scroll to the end is under way: the frames on its way down are not the view leaving the end.
  const towardEnd = useRef(false);
  const [away, setAway] = useState(false);
  const follow = useCallback((next: boolean) => {
    followingNow.current = next;
    setAway(!next);
  }, []);
  const following = useCallback(() => followingNow.current, []);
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
        towardEnd.current = true;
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
    const top = opened.current?.top() ?? null;
    // The place to open at while the rows do not reach it yet (the conversation still being drawn): the view goes there
    // as they grow, until the reader scrolls, and it is the place kept if the log leaves first.
    let wanted: number | null = null;
    const reach = () => {
      if (wanted !== null) {
        el.scrollTop = wanted;
        lastTop.current = el.scrollTop;
        if (Math.abs(el.scrollTop - wanted) < 1) {
          wanted = null;
        }
      }
    };
    if (top === null) {
      pin();
    } else {
      follow(false);
      wanted = top;
      reach();
      lastHeight.current = el.clientHeight;
    }
    const watch = watchUserScroll(el);
    const onScroll = () => {
      const user = watch.byUser();
      if (user) {
        wanted = null;
      }
      // The view got shorter or taller (a band opened under it, the keyboard, a rotation): the browser keeps its
      // offset or nudges it by a pixel, and neither is the reader leaving the end. The resize observer pins it.
      const resized = el.clientHeight !== lastHeight.current;
      lastHeight.current = el.clientHeight;
      const next = resized
        ? followingNow.current
        : followsAfterScroll(followingNow.current, lastTop.current, el, user);
      lastTop.current = el.scrollTop;
      const off = distanceFromBottom(el) > STICK_THRESHOLD;
      if (!off) {
        towardEnd.current = false;
      }
      if (next !== followingNow.current) {
        follow(next);
      }
      if (next && off && !user && !towardEnd.current) {
        pin();
      }
    };
    el.addEventListener("scroll", onScroll, { passive: true });
    // jsdom has none.
    const sizes =
      typeof ResizeObserver === "undefined"
        ? null
        : new ResizeObserver(() => {
            if (followingNow.current) {
              pin();
            } else {
              reach();
            }
          });
    sizes?.observe(el);
    // Its border box: the rows' bottom padding grows when the floating buttons show, which their content box does not see.
    sizes?.observe(rows, { box: "border-box" });
    return () => {
      opened.current?.keep(followingNow.current ? null : (wanted ?? lastTop.current));
      el.removeEventListener("scroll", onScroll);
      watch.stop();
      sizes?.disconnect();
    };
  }, [content, follow, pin, view]);
  return { away, following, scrollToEnd };
}
