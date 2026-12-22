import { messageOf } from "@overlord/api/errors";
import { answeringStart, requestRestart, restartQuery } from "@overlord/api/restart/restart";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useEffect, useRef, useState } from "react";

/** How often the restart dialog asks whether a new overlordd answers. */
export const RESTART_POLL_MS = 1_000;
/** How long the restart dialog waits for a new overlordd before it says none came back. */
export const RESTART_TIMEOUT_MS = 90_000;

export type RestartTiming = { readonly pollMs: number; readonly timeoutMs: number };

const TIMING: RestartTiming = { pollMs: RESTART_POLL_MS, timeoutMs: RESTART_TIMEOUT_MS };

/**
 * Where a restart stands: the user confirming it, the request on its way, overlordd going down and coming back (the run
 * that went down started at `from`, the wait began at `since`), or no new overlordd within the timeout.
 */
export type RestartPhase =
  | { readonly kind: "confirm" }
  | { readonly kind: "sending" }
  | { readonly kind: "restarting"; readonly from: number; readonly since: number }
  | { readonly kind: "lost"; readonly from: number };

const CONFIRM: RestartPhase = { kind: "confirm" };

/**
 * Before the deadline, a different run means overlordd is back. At the deadline the observation ends, even if a
 * different run answers later.
 */
export function pollVerdict(
  from: number,
  answered: number | null,
  elapsedMs: number,
  timeoutMs: number,
): "back" | "waiting" | "lost" {
  if (elapsedMs >= timeoutMs) {
    return "lost";
  }
  return answered !== null && answered !== from ? "back" : "waiting";
}

function observeRestart(
  phase: Extract<RestartPhase, { kind: "restarting" }>,
  { pollMs, timeoutMs }: RestartTiming,
  finish: (verdict: "back" | "lost") => void,
): () => void {
  const observation = new AbortController();
  let pollTimer: ReturnType<typeof setTimeout>;
  const stop = () => {
    observation.abort();
    clearTimeout(pollTimer);
    clearTimeout(deadlineTimer);
  };
  const complete = (verdict: "back" | "lost") => {
    stop();
    finish(verdict);
  };
  // A status read may never settle, so the phase owns its deadline independently of polling.
  const deadlineTimer = setTimeout(() => complete("lost"), timeoutMs - (Date.now() - phase.since));
  const poll = async (): Promise<void> => {
    const answered = await answeringStart(observation.signal);
    if (observation.signal.aborted) {
      return;
    }
    const verdict = pollVerdict(phase.from, answered, Date.now() - phase.since, timeoutMs);
    if (verdict === "waiting") {
      pollTimer = setTimeout(() => void poll(), pollMs);
    } else {
      complete(verdict);
    }
  };
  pollTimer = setTimeout(() => void poll(), pollMs);
  return stop;
}

/**
 * The restart dialog: why overlordd refuses a restart now (read as the dialog opens), the refusal of the last attempt,
 * and the phase. Once overlordd took it, the dialog polls `GET /api/restart` every `pollMs` until a later run answers,
 * then closes, reads every query again; past `timeoutMs` it says none came back and offers to keep
 * waiting. It cannot be closed while the request is on its way or overlordd is coming back.
 */
export function useRestartDialog(
  open: boolean,
  onOpenChange: (open: boolean) => void,
  timing: RestartTiming = TIMING,
) {
  const queryClient = useQueryClient();
  const status = useQuery({ ...restartQuery, enabled: open });
  const [phase, setPhase] = useState<RestartPhase>(CONFIRM);
  const [error, setError] = useState<string | null>(null);
  const { pollMs, timeoutMs } = timing;
  // The latest callback, so a view passing an inline one never restarts the poll's timer on a render.
  const callbacks = useRef({ onOpenChange });
  callbacks.current = { onOpenChange };

  useEffect(() => {
    if (phase.kind !== "restarting") {
      return;
    }
    if (!open) {
      setPhase(CONFIRM);
      return;
    }
    return observeRestart(phase, { pollMs, timeoutMs }, (verdict) => {
      if (verdict === "lost") {
        setPhase({ from: phase.from, kind: "lost" });
      } else {
        setPhase(CONFIRM);
        callbacks.current.onOpenChange(false);
        void queryClient.invalidateQueries();
      }
    });
  }, [open, phase, pollMs, timeoutMs, queryClient]);

  const refusal = status.data?.refusal ?? null;
  return {
    changeOpen: (next: boolean) => {
      if (phase.kind === "sending" || phase.kind === "restarting") {
        return;
      }
      if (!next) {
        setError(null);
        setPhase(CONFIRM);
      }
      onOpenChange(next);
    },
    confirm: async () => {
      setError(null);
      setPhase({ kind: "sending" });
      try {
        const going = await requestRestart();
        setPhase({ from: going.started_ts, kind: "restarting", since: Date.now() });
      } catch (thrown) {
        setError(messageOf(thrown));
        setPhase(CONFIRM);
        void status.refetch();
      }
    },
    /** Confirm is offered: nothing refuses it as read, and no attempt runs. */
    confirmable: phase.kind === "confirm" && refusal === null,
    error,
    keepWaiting: () => {
      if (phase.kind === "lost") {
        setPhase({ from: phase.from, kind: "restarting", since: Date.now() });
      }
    },
    phase,
    refusal,
  };
}
