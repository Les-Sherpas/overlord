import { useEffect, useRef } from "react";

/** How long typing rests before what follows it (the URL, a count said aloud) catches up. */
export const SETTLE_MS = 300;

/**
 * Says `text` once it has stayed the same for {@link SETTLE_MS} and differs from what was said last (at first, what it
 * started as): a count that follows typing or a poll is said once it rests, never on every key or on a page's load.
 */
export function useSettledAnnounce(text: string, announce: (text: string) => void): void {
  const said = useRef(text);
  useEffect(() => {
    if (text === said.current) {
      return;
    }
    const timer = setTimeout(() => {
      said.current = text;
      announce(text);
    }, SETTLE_MS);
    return () => clearTimeout(timer);
  }, [text, announce]);
}
