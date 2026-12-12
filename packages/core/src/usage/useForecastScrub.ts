import { useCallback, useMemo, useState } from "react";
import type { Forecast } from "./forecast";
import {
  type ForecastReading,
  forecastAt,
  jumpCursor,
  snapCursor,
  stepCursor,
} from "./forecastReading";

export type ForecastScrub = {
  /** Epoch ms the cursor stands on; null: it follows now. */
  readonly cursor: number | null;
  /** Held in place: a pointer leaving does not clear it. */
  readonly pinned: boolean;
  /** The week at the cursor (at now without one). */
  readonly reading: ForecastReading;
  /** A pointer at `at`: snaps to an event within `toleranceMs`, else to the hour. */
  readonly place: (at: number, toleranceMs: number) => void;
  /** Moves by `deltaMs` (whole hours) and holds the cursor there. */
  readonly step: (deltaMs: number) => void;
  /** Goes to the next or previous event and holds the cursor there. */
  readonly jump: (direction: 1 | -1) => void;
  /** Goes to the end of the week and holds the cursor there. */
  readonly toEnd: () => void;
  readonly pin: (pinned: boolean) => void;
  /** Back to now, unpinned. */
  readonly clear: () => void;
};

/**
 * The scrub of the week forecast: one cursor, an absolute instant so the 15 s tick moving `start` does not move it,
 * clamped into the horizon. The pointer and the keyboard both go through it; the view only draws what it returns.
 */
export function useForecastScrub(forecast: Forecast): ForecastScrub {
  const [cursor, setCursor] = useState<number | null>(null);
  const [pinned, setPinned] = useState(false);
  const reading = useMemo(() => forecastAt(forecast, cursor ?? forecast.start), [forecast, cursor]);
  const place = useCallback(
    (at: number, toleranceMs: number) => setCursor(snapCursor(forecast, at, toleranceMs)),
    [forecast],
  );
  const step = useCallback(
    (deltaMs: number) => {
      setCursor(stepCursor(forecast, cursor, deltaMs));
      setPinned(true);
    },
    [forecast, cursor],
  );
  const jump = useCallback(
    (direction: 1 | -1) => {
      const target = jumpCursor(forecast, cursor, direction);
      if (target !== null) {
        setCursor(target);
        setPinned(true);
      }
    },
    [forecast, cursor],
  );
  const toEnd = useCallback(() => {
    setCursor(forecast.end);
    setPinned(true);
  }, [forecast]);
  const clear = useCallback(() => {
    setCursor(null);
    setPinned(false);
  }, []);
  return { cursor, pinned, reading, place, step, jump, toEnd, pin: setPinned, clear };
}
