import { gesturesText } from "./gestures.i18n";
/** The most the image zooms past its fitted size. */
export const MAX_SCALE = 4;
/** Two taps this close in time and place are a double tap. */
const DOUBLE_TAP_MS = 300;
const DOUBLE_TAP_PX = 30;
/** A swipe down this long, and more down than across, leaves full screen. */
const SWIPE_PX = 80;

export type Size = { readonly w: number; readonly h: number };
export type Point = { readonly x: number; readonly y: number };
/** Where a tap landed, and when. */
export type Tap = Point & { readonly t: number };

/** Whether a touch from `start` (none known counts as no move) to `end` is a swipe down on a picture at `scale`. */
export function isSwipeDown(start: Point | null, end: Point, scale: number): boolean {
  const dx = start === null ? 0 : end.x - start.x;
  const dy = start === null ? 0 : end.y - start.y;
  return scale <= 1.01 && dy >= SWIPE_PX && dy > Math.abs(dx);
}

/** Whether a tap at `at`, `now`, follows `last` closely enough in time and place to be a double tap. */
export function isDoubleTap(last: Tap | null, at: Point, now: number): boolean {
  return (
    last !== null &&
    now - last.t < DOUBLE_TAP_MS &&
    Math.hypot(at.x - last.x, at.y - last.y) < DOUBLE_TAP_PX
  );
}

/** The scale a double tap zooms a picture fitted at `ratio` to: its true size (100 %), or 2× where that is near fit. */
export function zoomTarget(ratio: number): number {
  const hundred = 1 / ratio;
  return Math.min(MAX_SCALE, hundred < 1.25 ? 2 : hundred);
}

/**
 * The pan that takes a picture at `scale` panned to `pan` to `target` scale with the point `focus` (in the stage's own
 * coordinates) staying where it is.
 */
export function zoomAbout(pan: Point, scale: number, target: number, focus: Point): Point {
  return {
    x: focus.x - ((focus.x - pan.x) * target) / scale,
    y: focus.y - ((focus.y - pan.y) * target) / scale,
  };
}

/** The scale that fits a picture of `natural` size whole in a stage of size `room`, aspect kept; 0 until both are known. */
export function fitRatio(natural: Size | null, room: Size): number {
  return natural === null || room.w === 0 ? 0 : Math.min(room.w / natural.w, room.h / natural.h);
}

/** How a zoom is said aloud: "Fit" at the fitted size, else the picture's size against its true one, in percent. */
export function zoomLabel(scale: number, ratio: number): string {
  return scale <= 1.01 ? gesturesText("fit") : `${Math.round(scale * ratio * 100)} %`;
}
