/**
 * Where the conversation's rows sit in its log, for the navigator: each anchored row's offset (`data-nav-key`), the
 * log's heights, the empty gutter left of its reading column, and the reader's scroll. Read in one pass per layout
 * change, never per row, and the scroll in one animation frame per frame.
 */

import {
  ABOVE,
  type Box,
  fluidGutter,
  type LogLayout,
  settle,
} from "@overlord/core/chat/navigator/layout";
import { type RefObject, useEffect, useLayoutEffect, useState } from "react";
import { scrollBehavior } from "@/lib/motion";
import { flashRow } from "../flash";
import { userScrolls } from "../useStickToBottom";
import { revealRow, undrawnBoxes } from "../useTranscriptWindow";

/** The attribute that marks an anchored row with its entry key: the rows the navigator measures and jumps to. */
export const NAV_KEY_ATTR = "data-nav-key";

const EMPTY: LogLayout = { boxes: new Map(), gutter: 0, height: 0, view: 0 };

/**
 * One pass over the log: every anchored row's box, its heights and its gutter. A row the log's window does not draw
 * takes the place the window counts for it.
 */
function measure(log: HTMLElement, fluid: boolean): LogLayout {
  const frame = log.getBoundingClientRect();
  const boxes = new Map<string, Box>(undrawnBoxes(log));
  for (const row of log.querySelectorAll<HTMLElement>(`[${NAV_KEY_ATTR}]`)) {
    const key = row.getAttribute(NAV_KEY_ATTR);
    if (key !== null) {
      const box = row.getBoundingClientRect();
      boxes.set(key, { height: box.height, top: box.top - frame.top + log.scrollTop });
    }
  }
  const first = log.firstElementChild;
  let gutter = first === null ? 0 : first.getBoundingClientRect().left - frame.left;
  if (fluid) {
    const style = getComputedStyle(log);
    gutter = fluidGutter(
      log.clientWidth,
      Number.parseFloat(style.paddingRight),
      Number.parseFloat(style.fontSize),
    );
  }
  return { boxes, gutter, height: log.scrollHeight, view: log.clientHeight };
}

/**
 * The log's layout, measured again in the next frame whenever `version` changes (the rows drawn) and whenever the log
 * or one of its rows changes size (a group opening, a picture loading, the pane resizing).
 */
export function useLogLayout(
  log: RefObject<HTMLElement | null>,
  version: unknown,
  fluid: boolean,
): LogLayout {
  const [layout, setLayout] = useState<LogLayout>(EMPTY);
  // biome-ignore lint/correctness/useExhaustiveDependencies: `version` is what the rows were drawn from; the body reads the DOM.
  useLayoutEffect(() => {
    const el = log.current;
    if (el === null) {
      return;
    }
    let frame = 0;
    const later = () => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(() => setLayout((prev) => settle(prev, measure(el, fluid))));
    };
    const sizes = new ResizeObserver(later);
    sizes.observe(el);
    for (const child of el.children) {
      sizes.observe(child);
    }
    later();
    return () => {
      cancelAnimationFrame(frame);
      sizes.disconnect();
    };
  }, [log, version, fluid]);
  return layout;
}

/** The log's scroll offset, read once per animation frame while it scrolls. */
export function useScrollTop(log: RefObject<HTMLElement | null>): number {
  const [top, setTop] = useState(0);
  useEffect(() => {
    const el = log.current;
    if (el === null) {
      return;
    }
    let frame = 0;
    const read = () => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(() => setTop(el.scrollTop));
    };
    el.addEventListener("scroll", read, { passive: true });
    read();
    return () => {
      cancelAnimationFrame(frame);
      el.removeEventListener("scroll", read);
    };
  }, [log]);
  return top;
}

/**
 * Scroll `log` to the row `key` names and tint it a moment: instant for one who asked for less motion. A row the log's
 * window does not draw is drawn first.
 */
export function jumpTo(log: HTMLElement, key: string): void {
  const row = revealRow(NAV_KEY_ATTR, key, log);
  if (row === null) {
    return;
  }
  const top = row.getBoundingClientRect().top - log.getBoundingClientRect().top + log.scrollTop;
  userScrolls(log);
  log.scrollTo({ behavior: scrollBehavior(), top: Math.max(0, top - ABOVE) });
  flashRow(row);
}
