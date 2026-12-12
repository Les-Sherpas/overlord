/**
 * The chat log's stick-to-bottom rule: whether the view keeps following the newest content after a scroll. The view
 * follows while it sits at the end or within `STICK_THRESHOLD` px of it; the user scrolling up past that stops it; a scroll
 * back down into it follows again. The DOM wiring (a scroll listener, a ResizeObserver pinning the end while it follows)
 * is the web's `useStickToBottom`.
 */

/** Pixels from the bottom within which the log counts as at its end. */
export const STICK_THRESHOLD = 8;

/** A scroller's metrics, as `Element` gives them. */
export type ScrollMetrics = {
  readonly scrollTop: number;
  readonly scrollHeight: number;
  readonly clientHeight: number;
};

/** How far the view's bottom edge is above the content's end; 0 at the end. */
export function distanceFromBottom(m: ScrollMetrics): number {
  return Math.max(0, m.scrollHeight - m.scrollTop - m.clientHeight);
}

/**
 * Whether the view follows the end after a scroll that took it from `previousTop` to `now`.
 * - At the end (within `threshold`): a scroll down or a stay follows; a scroll up keeps what it was, since the browser
 *   clamping the view after rows collapsed, or a nudge of a few px, is no request to stop.
 * - Above it: a scroll up stops following; a scroll down that does not reach the end keeps what it was.
 */
export function followsAfterScroll(
  following: boolean,
  previousTop: number,
  now: ScrollMetrics,
  threshold = STICK_THRESHOLD,
): boolean {
  // Subpixel jitter from zoom or fractional layout is no direction.
  const up = now.scrollTop < previousTop - 0.5;
  if (distanceFromBottom(now) <= threshold) {
    return up ? following : true;
  }
  return up ? false : following;
}
