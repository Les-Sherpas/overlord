/**
 * The split in a ticket's panel between its pinned facts (the summary, on top) and its history: the summary's height in
 * pixels, dragged or arrowed on the handle between them (the W3C window-splitter pattern, the summary as the primary
 * pane), held so the history keeps its floor. No height chosen yet, the summary fits its content up to 45% of the panel.
 */

/** The least the summary keeps: a couple of lines of facts. */
export const SUMMARY_MIN_PX = 96;

/** What the history keeps under the handle: its header and the list's `min-h-40`, the handle included. */
export const HISTORY_MIN_PX = 200;

/** An arrow key's step, the dock's own handle's. */
export const SPLIT_STEP_PX = 16;

/** Where the chosen height is remembered in this browser, as `{ summary: px }` (`useStoredSizes`). */
export const SUMMARY_SPLIT_KEY = "ticket.summary.height";

/** The tallest the summary may be in a panel `total` pixels tall: what leaves the history its floor. */
export function summaryMaxPx(total: number): number {
  return Math.max(SUMMARY_MIN_PX, Math.round(total - HISTORY_MIN_PX));
}

/** `px` held between the summary's floor and `summaryMaxPx(total)`, in whole pixels. */
export function clampSummary(px: number, total: number): number {
  return Math.min(summaryMaxPx(total), Math.max(SUMMARY_MIN_PX, Math.round(px)));
}

/**
 * The height a key on the handle asks for from `now`: ↑ shrinks the summary a step, ↓ grows it, Home gives it its
 * least, End its most. Null for any other key, which the handle leaves to the browser.
 */
export function summaryKeyTarget(key: string, now: number, total: number): number | null {
  switch (key) {
    case "ArrowUp":
      return clampSummary(now - SPLIT_STEP_PX, total);
    case "ArrowDown":
      return clampSummary(now + SPLIT_STEP_PX, total);
    case "Home":
      return SUMMARY_MIN_PX;
    case "End":
      return summaryMaxPx(total);
    default:
      return null;
  }
}

/** `px` as a whole share of `total`, what the handle's `aria-valuenow` says; 0 while the panel is unmeasured. */
export function percentOfPanel(px: number, total: number): number {
  return total > 0 ? Math.round((px / total) * 100) : 0;
}
