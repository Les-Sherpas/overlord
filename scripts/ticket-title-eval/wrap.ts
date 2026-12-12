/**
 * How many lines a ticket title takes in the Tasks table's Task column. The column is flexible (min 200 px, the title
 * `font-medium` at 14 px, `overflow-wrap: anywhere`); at its default width it holds about 40 characters a line, the
 * width the three-line titles of the 2026-12-10 screenshot imply (a 77-character title wrapped to 3 lines). Greedy word
 * wrap, a word longer than a line broken at the line's end.
 */
export const COLUMN_CHARS = 40;

const BLANKS = /\s+/u;

export function titleLines(title: string, width: number = COLUMN_CHARS): number {
  let lines = 1;
  let used = 0;
  for (const word of title.trim().split(BLANKS)) {
    let rest = [...word].length;
    if (word !== "" && used > 0 && used + 1 + rest <= width) {
      used += 1 + rest;
    } else if (word !== "") {
      if (used > 0) {
        lines += 1;
      }
      while (rest > width) {
        lines += 1;
        rest -= width;
      }
      used = rest;
    }
  }
  return lines;
}
