import type { SortKey } from "./view";

/** The Sort menu's choice for the page's own order. */
export const DEFAULT_SORT = "";

/**
 * The View menu's Sort choice a view's `sort` reads as: `DEFAULT_SORT` for the page's own order (`defaults`, or a sort
 * on no column the menu offers, as a page's hidden order column), else `<column>:asc` or `<column>:desc` for its first
 * key.
 */
export function sortChoice(
  sort: readonly SortKey[],
  offered: readonly string[],
  defaults: readonly SortKey[],
): string {
  const first = sort[0];
  const isDefault =
    sort.length === defaults.length &&
    sort.every((k, i) => k.id === defaults[i]?.id && k.desc === defaults[i]?.desc);
  if (first === undefined || isDefault || !offered.includes(first.id)) {
    return DEFAULT_SORT;
  }
  return `${first.id}:${first.desc ? "desc" : "asc"}`;
}

/** The sort a Sort choice sets: the page's `defaults` for `DEFAULT_SORT`, else that one column's key. */
export function sortOfChoice(choice: string, defaults: readonly SortKey[]): SortKey[] {
  const at = choice.lastIndexOf(":");
  if (choice === DEFAULT_SORT || at <= 0) {
    return [...defaults];
  }
  return [{ desc: choice.slice(at + 1) === "desc", id: choice.slice(0, at) }];
}
