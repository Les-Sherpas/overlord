import { type RefObject, useCallback, useEffect, useState } from "react";
import { scrollBehavior } from "@/lib/motion";

/**
 * How many of a scroller's rows sit above and below what it shows (a row counts once its middle is out of view), and a
 * page's scroll either way. The scroller must be positioned, so its rows' `offsetTop` counts from its own top. `rows`
 * names the rows drawn (their keys, joined): a new set is observed afresh, and a row that changes height in place is
 * measured again through its own observer, since the capped scroller's box does not move.
 */
export function useHiddenRows(list: RefObject<HTMLElement | null>, rows: string) {
  const [hidden, setHidden] = useState({ after: 0, before: 0 });
  useEffect(() => {
    const el = list.current;
    if (el === null || rows === "") {
      return;
    }
    const measure = () => {
      const top = el.scrollTop;
      const bottom = top + el.clientHeight;
      let before = 0;
      let after = 0;
      for (const row of el.children) {
        if (!(row instanceof HTMLElement)) {
          continue;
        }
        const mid = row.offsetTop + row.offsetHeight / 2;
        if (mid < top) {
          before += 1;
        } else if (mid > bottom) {
          after += 1;
        }
      }
      setHidden((was) => (was.before === before && was.after === after ? was : { after, before }));
    };
    measure();
    el.addEventListener("scroll", measure, { passive: true });
    const observer = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(measure);
    observer?.observe(el);
    for (const row of el.children) {
      observer?.observe(row);
    }
    return () => {
      el.removeEventListener("scroll", measure);
      observer?.disconnect();
    };
  }, [list, rows]);
  const scrollBy = useCallback(
    (dir: -1 | 1) => {
      const el = list.current;
      el?.scrollBy({ behavior: scrollBehavior(), top: dir * el.clientHeight * 0.8 });
    },
    [list],
  );
  return { ...hidden, scrollBy };
}
