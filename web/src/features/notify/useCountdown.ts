import {
  type FocusEvent,
  useEffect,
  useEffectEvent,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";

function subscribeVisibility(changed: () => void): () => void {
  document.addEventListener("visibilitychange", changed);
  return () => document.removeEventListener("visibilitychange", changed);
}

/**
 * A countdown of `ms` (Infinity: none) that calls `onDone` once it runs out, starting again when `restart` changes. It
 * pauses while the pointer is over the element given `handlers`, while focus is inside it and while the tab is hidden
 * (WCAG 2.2.1), keeping the time left.
 */
export function useCountdown(
  ms: number,
  onDone: () => void,
  restart: number,
): {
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
  const paused = hovered || focused || hidden;
  const left = useRef(ms);
  const done = useEffectEvent(onDone);
  // Cleanups run before effects: the timer below banks what it ran first, then a restart sets the whole time again.
  // biome-ignore lint/correctness/useExhaustiveDependencies: `restart` is the trigger.
  useEffect(() => {
    left.current = ms;
  }, [ms, restart]);
  // biome-ignore lint/correctness/useExhaustiveDependencies: `restart` is the trigger.
  useEffect(() => {
    if (!Number.isFinite(ms) || paused) {
      return;
    }
    const started = performance.now();
    const timer = setTimeout(() => done(), Math.max(0, left.current));
    return () => {
      clearTimeout(timer);
      left.current -= performance.now() - started;
    };
  }, [ms, restart, paused]);
  return {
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
