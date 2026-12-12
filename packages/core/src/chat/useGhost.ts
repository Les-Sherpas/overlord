import { useEffect, useRef, useState } from "react";
import type { PredictionView } from "./useComposerPrediction";

/** The ghost text of an offer, and the keys' two acts on it. */
export type Ghost = {
  /** The text to draw in the empty box; null when nothing is proposed now. */
  readonly text: string | null;
  /** The user took it: tells omp, and returns the text to insert (the caller writes it into the box). */
  readonly accept: () => string | null;
  /** The user declined it: it stays hidden until omp proposes another. */
  readonly dismiss: () => void;
};

/**
 * Whether omp's offer shows as ghost text: only in an empty box (`empty`) that takes input now (`open`). Typing, or
 * dismissing, retires that offer for good, so deleting the draft back to nothing does not bring it back; the next offer
 * is a new one. Painting an offer is reported to omp once.
 */
export function useGhost(
  prediction: PredictionView | undefined,
  { empty, open }: { readonly empty: boolean; readonly open: boolean },
): Ghost {
  const choices = prediction?.choices ?? null;
  const [retired, setRetired] = useState<readonly string[] | null>(null);
  const reported = useRef<readonly string[] | null>(null);
  const first = choices?.[0]?.trim() ?? "";
  const offered = choices !== null && first !== "" && retired !== choices;
  const text = offered && empty && open ? first : null;
  const typed = !empty;
  useEffect(() => {
    if (typed && choices !== null) {
      setRetired(choices);
    }
  }, [typed, choices]);
  const shown = prediction?.shown;
  useEffect(() => {
    if (text !== null && choices !== null && reported.current !== choices) {
      reported.current = choices;
      shown?.();
    }
  }, [text, choices, shown]);
  return {
    accept: () => {
      if (text === null || choices === null) {
        return null;
      }
      prediction?.accepted(0);
      return text;
    },
    dismiss: () => setRetired(choices),
    text,
  };
}
