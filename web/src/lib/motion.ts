import { useMediaQuery } from "./media";

/** Motion's animation features for `LazyMotion`, fetched after the first paint. */
export const loadMotionFeatures = () => import("./motionFeatures").then((r) => r.default);

/** The reader asked for less motion. Motion's own components read it through `MotionConfig reducedMotion="user"`. */
const REDUCED = "(prefers-reduced-motion: reduce)";

/** Whether the reader asked for less motion, re-rendering when that changes. */
export function useReducedMotion(): boolean {
  return useMediaQuery(REDUCED);
}

/** How a scroll the reader asked for moves, read when it starts: instantly for one who asked for less motion. */
export function scrollBehavior(): ScrollBehavior {
  return globalThis.matchMedia?.(REDUCED).matches === true ? "auto" : "smooth";
}
