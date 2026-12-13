import { type RefObject, useLayoutEffect } from "react";

/**
 * Publishes the width the log's scrollbar takes (none for an overlay scrollbar or a log too short to scroll) as
 * `--log-scrollbar` on the page's `.reading` root, so the column under the log (`chat-column`, `index.css`) ends where
 * the log's rows end. Read again whenever the log's content box changes, which a scrollbar appearing does.
 */
export function useLogScrollbar(log: RefObject<HTMLElement | null>): void {
  useLayoutEffect(() => {
    const el = log.current;
    const root = el?.closest<HTMLElement>(".reading");
    if (el == null || root == null) {
      return;
    }
    const publish = () => {
      root.style.setProperty("--log-scrollbar", `${el.offsetWidth - el.clientWidth}px`);
    };
    publish();
    // jsdom has no ResizeObserver: there the first measure stands.
    const sizes = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(publish);
    sizes?.observe(el);
    return () => {
      sizes?.disconnect();
      root.style.removeProperty("--log-scrollbar");
    };
  }, [log]);
}
