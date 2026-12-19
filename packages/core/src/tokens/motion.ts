/**
 * The house motion, in Motion's units; `css.ts` renders the same values as `--motion-fast`, `--motion-duration`,
 * `--motion-slow`, `--ease-out` and `--ease-move`. `--motion-duration` is a routine change (a fold, a panel coming in),
 * `--motion-fast` an exit, `--motion-slow` layout travel (the rail folding); `--ease-out` is the easing of what
 * arrives, `--ease-move` of what travels or resizes.
 */
export const MOTION_FAST_S = 0.1;
export const MOTION_DURATION_S = 0.15;
export const MOTION_SLOW_S = 0.24;

/** The same three durations in milliseconds, for the Web Animations API and timers. */
export const MOTION_FAST_MS = MOTION_FAST_S * 1000;
export const MOTION_DURATION_MS = MOTION_DURATION_S * 1000;
export const MOTION_SLOW_MS = MOTION_SLOW_S * 1000;

export const MOTION_EASE = [0.16, 1, 0.3, 1] as const;
export const MOTION_EASE_MOVE = [0.4, 0, 0.2, 1] as const;

/**
 * The distances of the house's shared-axis transitions, in px. A push (the dock reader opening over its list) brings the
 * new surface `MOTION_PUSH_PX` in from the side it lives on while the surface it covers recedes `MOTION_RECEDE_PX` the
 * other way; a swap between siblings (a dock tab, the next item in a reader) nudges both by `MOTION_NUDGE_PX` along the
 * axis of travel. A reader who asked for less motion gets the fades alone.
 */
export const MOTION_PUSH_PX = 40;
export const MOTION_RECEDE_PX = 16;
export const MOTION_NUDGE_PX = 8;

/** Motion `layout` travel: critically damped, no overshoot, keeping its velocity when interrupted. */
export const LAYOUT_SPRING = { bounce: 0, type: "spring", visualDuration: MOTION_SLOW_S } as const;

/** A Motion cubic as CSS reads it, for the Web Animations API. */
export function cubic(ease: readonly [number, number, number, number]): string {
  return `cubic-bezier(${ease.join(", ")})`;
}

/** A horizontal shift as a CSS transform, for the Web Animations API (`translateX(8px)`). */
export function shiftX(px: number): string {
  return `translateX(${px}px)`;
}

/** Seconds as a CSS time. */
export function cssSeconds(seconds: number): string {
  return `${Math.round(seconds * 1000)}ms`;
}
