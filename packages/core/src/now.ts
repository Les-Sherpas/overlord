import { createContext, useContext, useSyncExternalStore } from "react";
import { MINUTE_MS } from "./time";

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

/** A fixed display clock for an isolated preview, in epoch milliseconds. Null reads wall time. */
export const FixedNow = createContext<number | null>(null);

const tick = (): number => now;
const noop = () => undefined;
const subscribeFixed = () => noop;

function useClock(project?: (at: number) => number): number {
  const fixed = useContext(FixedNow);
  const read =
    fixed === null && project === undefined
      ? tick
      : () => {
          const at = fixed ?? tick();
          return project === undefined ? at : project(at);
        };
  return useSyncExternalStore(fixed === null ? subscribe : subscribeFixed, read, read);
}

/** The shared instant, epoch milliseconds, re-rendering its reader once a second while it is mounted. */
export function useNow(): number {
  return useClock();
}

const minuteStart = (at: number): number => Math.floor(at / MINUTE_MS) * MINUTE_MS;

/** The start of the current minute, never a future instant. For schedules with minute precision. */
export function useMinuteNow(): number {
  return useClock(minuteStart);
}

/** The step for a page whose times read as an age in minutes ("12m ago"): finer would only redraw the same text. */
export const AGE_STEP_MS = 10_000;

/**
 * The shared instant in steps of `stepMs`: its reader re-renders only when a step passes, so a page of many rows whose
 * times read in minutes is not drawn again every second. A step rounds up, so a thing that just happened never reads
 * as still ahead ("in 7s"). Use `useNow` for deadlines rather than this display clock.
 */
export function useNowEvery(stepMs: number): number {
  return useClock((at) => at - (at % stepMs) + stepMs);
}
