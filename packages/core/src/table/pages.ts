/** How many pages `total` rows fill at `size` a page: at least one, the empty list's. */
export function pageCount(total: number, size: number): number {
  return Math.max(1, Math.ceil(total / size));
}

/** Where the pager skips pages: right after page `after`. */
export type Gap = { readonly after: number };

/**
 * The page numbers the pager offers, in order, a gap where it skips some: the first and the last always, the current
 * one and its neighbours. A gap that would hide a single page shows that page instead.
 */
export function pageList(page: number, pages: number): (number | Gap)[] {
  const wanted = new Set([1, page - 1, page, page + 1, pages].filter((p) => p >= 1 && p <= pages));
  const sorted = [...wanted].toSorted((a, b) => a - b);
  const out: (number | Gap)[] = [];
  let last: number | null = null;
  for (const p of sorted) {
    if (last !== null && p - last === 2) {
      out.push(last + 1);
    } else if (last !== null && p - last > 2) {
      out.push({ after: last });
    }
    out.push(p);
    last = p;
  }
  return out;
}
