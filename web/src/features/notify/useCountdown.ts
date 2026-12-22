import {
  type FocusEvent,
  useEffectEvent,
  useLayoutEffect,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";

function subscribeVisibility(changed: () => void): () => void {
  document.addEventListener("visibilitychange", changed);
  return () => document.removeEventListener("visibilitychange", changed);
}

type Clock = {
  readonly expiresAt: number | undefined;
  readonly id: number;
  readonly ms: number;
  readonly restart: number;
  left: number;
  until: number | null;
};

function leftAt(clock: Clock, now: number): number {
  if (clock.expiresAt !== undefined) {
    return Math.max(0, clock.expiresAt - Date.now());
  }
  return clock.until === null ? clock.left : Math.max(0, clock.until - now);
}

/** One work line's clock, shared between its hosts and replaced when the live notice changes. */
export type CountdownMemory = { current: Clock | null };

/**
 * An ordinary countdown pauses on hover, focus and tab hiding. An external action already scheduled to run at
 * `expiresAt` cannot pause. `memory` keeps the clock when the same notification moves to a different host.
 */
export function useCountdown({
  id,
  ms,
  onDone,
  restart,
  expiresAt,
  memory,
}: {
  readonly id: number;
  readonly ms: number;
  readonly onDone: () => void;
  readonly restart: number;
  readonly expiresAt?: number | undefined;
  readonly memory?: CountdownMemory | undefined;
}): {
  readonly elapsed: number;
  readonly paused: boolean;
  readonly handlers: {
    readonly onPointerEnter: () => void;
    readonly onPointerLeave: () => void;
    readonly onFocus: () => void;
    readonly onBlur: (event: FocusEvent<HTMLElement>) => void;
  };
} {
  const [hovered, setHovered] = useState(false);
  const [focused, setFocused] = useState(false);
  const hidden = useSyncExternalStore(subscribeVisibility, () => document.hidden);
  const paused = expiresAt === undefined && (hovered || focused || hidden);
  const drawn = useRef<Clock | null>(null);
  const bank = memory ?? drawn;
  const [elapsed, setElapsed] = useState(0);
  const done = useEffectEvent(onDone);

  useLayoutEffect(() => {
    const saved = bank.current;
    const clock =
      saved?.id === id &&
      saved.ms === ms &&
      saved.restart === restart &&
      saved.expiresAt === expiresAt
        ? saved
        : { expiresAt, id, left: ms, ms, restart, until: null };
    const now = performance.now();
    const left = leftAt(clock, now);

    // Only a new DOM drain needs an offset; CSS preserves the position on ordinary pause/resume.
    if (drawn.current !== clock) {
      drawn.current = clock;
      setElapsed(Number.isFinite(ms) ? Math.max(0, ms - left) : 0);
    }
    bank.current = clock;
    if (paused) {
      clock.left = left;
      clock.until = null;
      return;
    }
    if (!Number.isFinite(left)) {
      return;
    }
    if (expiresAt === undefined) {
      clock.until ??= now + left;
    }
    const timer = setTimeout(() => done(), left);
    return () => clearTimeout(timer);
  }, [id, ms, restart, expiresAt, bank, paused]);
  return {
    elapsed,
    handlers: {
      onBlur: (event) => {
        if (!event.currentTarget.contains(event.relatedTarget)) {
          setFocused(false);
        }
      },
      onFocus: () => setFocused(true),
      onPointerEnter: () => setHovered(true),
      onPointerLeave: () => setHovered(false),
    },
    paused,
  };
}
