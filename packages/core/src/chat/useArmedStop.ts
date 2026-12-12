import { messageOf } from "@overlord/api/errors";
import { useMutation } from "@tanstack/react-query";
import { useRef, useState } from "react";

/** How long a first Esc or Stop press waits for the second that stops the turn. */
const ARMED_MS = 2_000;

/** What armed the stop: the Esc key or the Stop button, which the hint names. */
type ArmedBy = "key" | "button";

/**
 * Stopping a turn takes two presses: the first arms, the second within `ARMED_MS` calls `abort`. One stray press never
 * stops a turn. `armed` is what armed it, null when nothing is.
 */
export function useArmedStop(
  abort: () => Promise<unknown>,
  report: (error: string | null) => void,
): {
  readonly armed: ArmedBy | null;
  readonly armOrStop: (by: ArmedBy) => void;
  /** Takes the arm back without stopping: its second press no longer means what the first said. */
  readonly disarm: () => void;
} {
  const [armed, setArmed] = useState<ArmedBy | null>(null);
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const stop = useMutation({
    mutationFn: () => abort(),
    onError: (thrown) => report(messageOf(thrown)),
  });

  const armOrStop = (by: ArmedBy) => {
    clearTimeout(timer.current);
    if (armed !== null) {
      report(null);
      setArmed(null);
      stop.mutate();
      return;
    }
    setArmed(by);
    timer.current = setTimeout(() => setArmed(null), ARMED_MS);
  };

  const disarm = () => {
    clearTimeout(timer.current);
    setArmed(null);
  };

  return { armOrStop, armed, disarm };
}
