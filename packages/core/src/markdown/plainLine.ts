/** The block markers a line opens with, at any nesting depth: heading, quote, bullet, number, task box. */
const BLOCK_MARKER = /^\s*(?:#{1,6}\s+|>\s?|[-*+]\s+(?:\[[ xX]\]\s+)?|\d+[.)]\s+)/;

/** The separator between two lines of a note once they share one row. */
export const LINE_JOIN = " · ";

/** One line without its syntax: block markers, link and image targets, emphasis and code marks. Emoji and words stay. */
function plainOf(line: string): string {
  let rest = line;
  for (
    let next = rest.replace(BLOCK_MARKER, "");
    next !== rest;
    next = rest.replace(BLOCK_MARKER, "")
  ) {
    rest = next;
  }
  return rest
    .replace(/!?\[([^\]]*)\]\([^)]*\)/g, "$1")
    .replace(/<(https?:\/\/[^>\s]+)>/g, "$1")
    .replace(/(\*\*|__|~~)(.+?)\1/g, "$2")
    .replace(/(?<![\w*])([*_])(?=\S)(.+?)(?<=\S)\1(?![\w*])/g, "$2")
    .replace(/`+([^`]*)`+/g, "$1")
    .replace(/\s+/g, " ")
    .trim();
}

/**
 * A Markdown note as one plain line for a row, a tooltip label or a chip reason: no syntax characters, each non-empty
 * line joined to the next by `LINE_JOIN`. Truncation is the view's (CSS ellipsis), so no markup is ever cut here.
 */
export function plainLine(markdown: string): string {
  return markdown
    .split("\n")
    .filter((line) => !/^\s*(?:```|~~~)/.test(line))
    .map(plainOf)
    .filter((line) => line !== "")
    .join(LINE_JOIN);
}
