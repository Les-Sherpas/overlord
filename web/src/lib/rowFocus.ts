/**
 * The focus of a row (a `Button` `row`) or `<a>` link on the panel: the solid 2px ring-coloured outline buttons draw (3:1
 * on every surface, WCAG 1.4.11), so a keyboard reader sees one focus language, never the browser's outline.
 */
export const ROW_FOCUS =
  "rounded-md outline-none focus-visible:outline-2 focus-visible:outline-solid focus-visible:outline-offset-2 focus-visible:outline-ring";

/** A `<details>` summary on the panel: a 44px row on touch, the row focus ring on a keyboard. */
export const SUMMARY = `w-fit cursor-pointer pointer-coarse:flex pointer-coarse:min-h-11 pointer-coarse:items-center ${ROW_FOCUS}`;
