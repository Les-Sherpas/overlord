/** The place an arrow key moves a highlight to from `at`: `step` rows on, wrapping round the `count` rows; 0 when none. */
export function nextHighlight(at: number, step: 1 | -1, count: number): number {
  return count === 0 ? 0 : (at + step + count) % count;
}
