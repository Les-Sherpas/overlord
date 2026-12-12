/**
 * The row `key` (`j` on, `k` back) opens from the row `shown` in `order`: none past either end or with no panel open;
 * from a row no longer in `order`, the first for `j` and the last for `k`.
 */
export function stepTarget(
  shown: string | null,
  order: readonly string[],
  key: string,
): string | undefined {
  if (shown === null) {
    return undefined;
  }
  const forward = key.toLowerCase() === "j";
  const at = order.indexOf(shown);
  if (at === -1) {
    return forward ? order[0] : order.at(-1);
  }
  return order[at + (forward ? 1 : -1)];
}
