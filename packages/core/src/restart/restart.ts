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
 * What one poll's answer means: a run that started later than `from` is the restarted overlordd; the old run still
 * answering, or none answering, is waiting until `timeoutMs` passed.
 */
export function pollVerdict(
  from: number,
  answered: number | null,
  elapsedMs: number,
  timeoutMs: number,
): "back" | "waiting" | "lost" {
  if (answered !== null && answered !== from) {
    return "back";
  }
  return elapsedMs >= timeoutMs ? "lost" : "waiting";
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
    let stopped = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const poll = async (): Promise<void> => {
      const answered = await answeringStart();
      if (stopped) {
        return;
      }
      const verdict = pollVerdict(phase.from, answered, Date.now() - phase.since, timeoutMs);
      if (verdict === "back") {
        setPhase(CONFIRM);
        callbacks.current.onOpenChange(false);
        void queryClient.invalidateQueries();
      } else if (verdict === "lost") {
        setPhase({ from: phase.from, kind: "lost" });
      } else {
        timer = setTimeout(() => void poll(), pollMs);
      }
    };
    timer = setTimeout(() => void poll(), pollMs);
    return () => {
      stopped = true;
      clearTimeout(timer);
    };
  }, [phase, pollMs, timeoutMs, queryClient]);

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
