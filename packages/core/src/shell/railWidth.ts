/** Where the rail's width is remembered in this browser, as `{ "rail": <px> }` (`useStoredSizes`). */
export const RAIL_WIDTH_KEY = "shell.rail.width";

/** The rail's width until one is dragged: the 16rem it always had. */
export const RAIL_WIDTH_DEFAULT_PX = 256;
/** Narrowest: the pages' words and their counts still fit beside their icons. */
export const RAIL_WIDTH_MIN_PX = 200;
/** Widest: the page keeps most of a laptop's frame. */
export const RAIL_WIDTH_MAX_PX = 480;

/** `px` held between the rail's bounds, rounded to a whole pixel; the default for a value that is no number. */
export function clampRailWidth(px: number | undefined): number {
  if (px === undefined || !Number.isFinite(px)) {
    return RAIL_WIDTH_DEFAULT_PX;
  }
  return Math.round(Math.min(RAIL_WIDTH_MAX_PX, Math.max(RAIL_WIDTH_MIN_PX, px)));
}
