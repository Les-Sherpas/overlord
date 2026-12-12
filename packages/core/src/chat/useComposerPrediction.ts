import { tellComposerPrediction } from "@overlord/api/chat/prediction";
import { useCallback, useEffect, useMemo, useState } from "react";
import type { ChatState } from "./fold";

/** omp's next-message offer as the composer draws it, and the two reports it owes omp about it. */
export type PredictionView = {
  /** The offer, most likely first; null when omp holds none or the user turned offers off. */
  readonly choices: readonly string[] | null;
  /** The composer painted the offer. */
  readonly shown: () => void;
  /** The composer inserted choice `rank` (0 the first) into the box. */
  readonly accepted: (rank: number) => void;
};

/**
 * The session's next-message offer. While `enabled` and the event stream is `connected`, asks overlordd to subscribe
 * to omp's offers (omp requests and bills none before that, and a restarted omp forgets it: every join subscribes
 * again) and keeps the answer until the stream says otherwise. Failures leave no offer: they are not the user's to act on.
 */
export function useComposerPrediction(
  session: string,
  project: string,
  {
    enabled,
    connected,
    state,
  }: {
    readonly enabled: boolean;
    readonly connected: boolean;
    readonly state: ChatState;
  },
): PredictionView {
  const [seed, setSeed] = useState<readonly string[] | null>(null);
  useEffect(() => {
    if (!enabled || !connected) {
      return;
    }
    let current = true;
    tellComposerPrediction(session, project, { event: "subscribe" }).then(
      (answer) => {
        if (current) {
          setSeed(answer.choices);
        }
      },
      () => undefined,
    );
    return () => {
      current = false;
      setSeed(null);
    };
  }, [session, project, enabled, connected]);
  const report = useCallback(
    (body: Parameters<typeof tellComposerPrediction>[2]) => {
      tellComposerPrediction(session, project, body).catch(() => undefined);
    },
    [session, project],
  );
  const shown = useCallback(() => report({ event: "shown" }), [report]);
  const accepted = useCallback((rank: number) => report({ event: "accepted", rank }), [report]);
  // The stream's word wins once it has spoken; the subscribe answer covers the time before.
  const heard = state.prediction === undefined ? seed : state.prediction;
  const choices = enabled ? heard : null;
  return useMemo(() => ({ accepted, choices, shown }), [accepted, choices, shown]);
}
