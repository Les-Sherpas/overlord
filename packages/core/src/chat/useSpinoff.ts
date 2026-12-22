import {
  abortSpinoff,
  closeSpinoff,
  joinSpinoffStream,
  openSpinoff,
  pingSpinoff,
  promptSpinoff,
} from "@overlord/api/chat/spinoff";
import { messageOf } from "@overlord/api/errors";
import type { SessionEventFrame } from "@overlord/api/events";
import { useCallback, useEffect, useReducer, useRef, useState } from "react";
import { type ChatState, fold, initial } from "./fold";

/** How often the open spin-off tells overlordd the browser still shows it; overlordd destroys one silent for 90 s. */
export const SPINOFF_PING_MS = 30_000;

type Action =
  | { readonly type: "frame"; readonly frame: SessionEventFrame; readonly at: number }
  | { readonly type: "submit"; readonly at: number }
  | { readonly type: "settled"; readonly admitted: boolean }
  | { readonly type: "reset" };

type ForkTurn = {
  readonly chat: ChatState;
  readonly submitting: boolean;
  readonly optimisticStart: number | null;
};

function initialTurn(): ForkTurn {
  return { chat: initial([]), optimisticStart: null, submitting: false };
}

function reduce(state: ForkTurn, action: Action): ForkTurn {
  switch (action.type) {
    case "frame": {
      const { at, frame } = action;
      const chat = fold(state.chat, frame, at);
      // An idle hello can belong to the initial connection just before the prompt arrived.
      const turnReported =
        (frame.event === "agent" &&
          (frame.data?.type === "agent_start" || frame.data?.type === "agent_end")) ||
        (frame.event === "overlord" &&
          frame.data.type === "hello" &&
          (frame.data.busy || !state.submitting));
      const optimisticStart = turnReported ? null : state.optimisticStart;
      return chat === state.chat && optimisticStart === state.optimisticStart
        ? state
        : { ...state, chat, optimisticStart };
    }
    case "submit":
      return { ...state, optimisticStart: action.at, submitting: true };
    case "settled":
      return {
        ...state,
        optimisticStart: action.admitted ? state.optimisticStart : null,
        submitting: false,
      };
    case "reset":
      return initialTurn();
  }
}

/** What `useSpinoff` hands the window. */
export type SpinoffChat = {
  /** The fork's conversation since it opened: only what was said in it, never the transcript it copied. */
  readonly chat: ChatState;
  /** The fork is running and listening: a message can be sent. */
  readonly ready: boolean;
  /** A submitted prompt is still awaiting admission. */
  readonly submitting: boolean;
  /** Why the fork could not open, or the last send failed; null otherwise. */
  readonly error: string | null;
  readonly send: (message: string) => Promise<boolean>;
  readonly stop: () => void;
  /** Destroys the fork for good; resolves once overlordd answered, failed or not. */
  readonly close: () => Promise<void>;
  /** Opens a fork again after a failure to open. */
  readonly retry: () => void;
};

/**
 * A spin-off of `session`: forked when the hook mounts, destroyed when it unmounts or `close` runs. Its events fold into
 * a chat of their own (`fold` over `initial([])`), so nothing it says is ever drawn in, or written to, `session`'s.
 */
export function useSpinoff(project: string, session: string): SpinoffChat {
  const [{ chat, optimisticStart, submitting }, dispatch] = useReducer(
    reduce,
    undefined,
    initialTurn,
  );
  const [ready, setReady] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [attempt, setAttempt] = useState(0);
  const id = useRef<string | null>(null);

  useEffect(() => {
    // One fork per run of this effect; `attempt` makes a retry a new run.
    void attempt;
    let live = true;
    let stream: { readonly close: () => void } | null = null;
    let stopPinging = (): void => undefined;
    setError(null);
    setReady(false);
    dispatch({ type: "reset" });
    openSpinoff(project, session).then(
      (opened) => {
        if (!live) {
          void closeSpinoff(opened).catch(() => undefined);
          return;
        }
        id.current = opened;
        stream = joinSpinoffStream(opened, {
          onError: () => undefined,
          onFrame: (frame) => {
            if (id.current === opened) {
              dispatch({ at: Date.now(), frame, type: "frame" });
            }
          },
          onOpen: () => {
            if (id.current === opened) {
              setReady(true);
            }
          },
        });
        const timer = globalThis.setInterval(() => {
          void pingSpinoff(opened).catch(() => undefined);
        }, SPINOFF_PING_MS);
        stopPinging = () => globalThis.clearInterval(timer);
      },
      (thrown) => {
        if (live) {
          setError(messageOf(thrown));
        }
      },
    );
    return () => {
      live = false;
      stream?.close();
      stopPinging();
      const opened = id.current;
      id.current = null;
      if (opened !== null) {
        void closeSpinoff(opened).catch(() => undefined);
      }
    };
  }, [attempt, project, session]);

  const send = useCallback(async (message: string) => {
    const opened = id.current;
    if (opened === null) {
      return false;
    }
    setError(null);
    dispatch({ at: Date.now(), type: "submit" });
    try {
      await promptSpinoff(opened, message);
      if (id.current === opened) {
        dispatch({ admitted: true, type: "settled" });
      }
      return true;
    } catch (thrown) {
      if (id.current === opened) {
        dispatch({ admitted: false, type: "settled" });
        setError(messageOf(thrown));
      }
      return false;
    }
  }, []);

  const stop = useCallback(() => {
    const opened = id.current;
    if (opened !== null) {
      void abortSpinoff(opened).catch((thrown) => setError(messageOf(thrown)));
    }
  }, []);

  const close = useCallback(async () => {
    const opened = id.current;
    id.current = null;
    if (opened !== null) {
      await closeSpinoff(opened).catch(() => undefined);
    }
  }, []);

  const retry = useCallback(() => setAttempt((n) => n + 1), []);

  return {
    chat:
      optimisticStart === null || chat.busy
        ? chat
        : { ...chat, busy: true, startedAt: optimisticStart },
    close,
    error,
    ready,
    retry,
    send,
    stop,
    submitting,
  };
}
