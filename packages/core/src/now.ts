import { useSyncExternalStore } from "react";

/**
 * The page's one clock: every "3m ago" reads the same instant, and it moves once a second rather than on every
 * render. Reading `Date.now()` in a component makes the render impure — React Compiler bails out of it, and two
 * components drawn in the same pass disagree about now.
 */

const TICK_MS = 1000;

let now = Date.now();
let timer: ReturnType<typeof setInterval> | null = null;
const listeners = new Set<() => void>();

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  if (timer === null) {
    now = Date.now();
    timer = setInterval(() => {
      now = Date.now();
      for (const one of listeners) {
        one();
      }
    }, TICK_MS);
  }
  return () => {
    listeners.delete(listener);
    if (listeners.size === 0 && timer !== null) {
      clearInterval(timer);
      timer = null;
    }
  };
}

function tick(): number {
  return now;
}

/** The shared instant, epoch milliseconds, re-rendering its reader once a second while it is mounted. */
export function useNow(): number {
  return useSyncExternalStore(subscribe, tick, tick);
}

/** The step for a page whose times read as an age in minutes ("12m ago"): finer would only redraw the same text. */
export const AGE_STEP_MS = 10_000;

/**
 * The shared instant in steps of `stepMs`: its reader re-renders only when a step passes, so a page of many rows whose
 * times read in minutes is not drawn again every second. A step rounds up, so a thing that just happened never reads
 * as still ahead ("in 7s").
 */
export function useNowEvery(stepMs: number): number {
  const stepped = () => now - (now % stepMs) + stepMs;
  return useSyncExternalStore(subscribe, stepped, stepped);
}
