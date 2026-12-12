import {
  AuthRefused,
  AuthUnsendable,
  loginOptions,
  meQuery,
  SessionGone,
  signIn,
} from "@overlord/api/auth";
import type { LoginOptions } from "@overlord/api/client/types.gen";
import { isPlatformRefusal, WebauthnError } from "@overlord/api/platform";
import { type QueryClient, useMutation, useQuery } from "@tanstack/react-query";
import { useCallback, useEffect, useEffectEvent, useRef, useState } from "react";

/**
 * Who is signed in, for a pre-session page. A "no session" already on hand is trusted rather than refetched on
 * mount, so a page reached from another (or from a redirect) draws its signed-out card at once instead of a
 * "checking" card that is replaced a moment later.
 */
export function useSession() {
  return useQuery({
    ...meQuery,
    refetchOnMount: (query) => !(query.state.error instanceof SessionGone),
  });
}

/** How long overlordd's login limiter takes to give an address one more attempt. */
const COOLDOWN_MS = 12_000;

/**
 * One passkey step the owner starts with a click: `start` runs it with a signal that `cancel` fires, so the
 * browser's prompt can be abandoned from the page; an abandoned step returns to rest with no error. After a 429
 * the step is `cooling` until overlordd will take another attempt. `onDone` runs once it succeeds, `onFailed` once it
 * fails.
 */
export function usePasskeyStep(
  run: (signal: AbortSignal) => Promise<void>,
  onDone: () => void,
  onFailed?: () => void,
) {
  const controller = useRef<AbortController | null>(null);
  const [cooling, setCooling] = useState(false);
  const step = useMutation({
    mutationFn: async (): Promise<"done" | "cancelled"> => {
      const own = new AbortController();
      controller.current = own;
      try {
        await run(own.signal);
        return "done";
      } catch (thrown) {
        // Only the abort's own failures read as a cancel (the aborted prompt, or the cut-off fetch the client reports
        // as no answer); anything else, such as the unabortable final request's answer, still shows.
        const cut =
          (isPlatformRefusal(thrown) && thrown.name === "AbortError") ||
          (thrown instanceof AuthRefused && thrown.status === 0);
        if (own.signal.aborted && cut) {
          return "cancelled";
        }
        throw thrown;
      }
    },
    onError: (thrown) => {
      if (thrown instanceof AuthRefused && thrown.status === 429) {
        setCooling(true);
      }
      onFailed?.();
    },
    onSuccess: (outcome) => {
      if (outcome === "done") {
        onDone();
      }
    },
  });
  useEffect(() => {
    if (!cooling) {
      return;
    }
    const timer = setTimeout(() => setCooling(false), COOLDOWN_MS);
    return () => clearTimeout(timer);
  }, [cooling]);
  useEffect(() => () => controller.current?.abort(), []);
  const start = () => {
    if (step.isPending || cooling) {
      return;
    }
    step.mutate();
  };
  return {
    cancel: () => controller.current?.abort(),
    cancelled: step.data === "cancelled",
    cooling,
    done: step.data === "done",
    error: step.error,
    isError: step.isError,
    start,
    waiting: step.isPending || step.data === "done",
  };
}

/** The autofill's wait, and the login challenge it fetched until the modal prompt takes it. */
type Held = {
  readonly controller: AbortController;
  options: Promise<LoginOptions> | null;
  at: number;
  fetched: boolean;
};

/** overlordd's challenges last five minutes; one older than this is not handed on. */
const CHALLENGE_MS = 4 * 60_000;

/**
 * Passkey autofill: where the browser supports it, a sign-in waits on the page's passkey field from load, so picking
 * the passkey from the field's suggestions signs in without a click. `take` stops it before the modal prompt and
 * hands that prompt its challenge, so the click spends no second login attempt; `rearm` starts a new wait after a
 * modal attempt. `trouble` is a sign-in the autofill started that failed past the browser's prompt.
 * `conditionalAvailable` says whether the platform supports the autofill.
 */
export function useConditionalSignIn(
  queryClient: QueryClient,
  enabled: boolean,
  onSignedIn: () => void,
  conditionalAvailable: () => Promise<boolean>,
) {
  const [available, setAvailable] = useState(false);
  const [trouble, setTrouble] = useState<unknown>(null);
  const [round, setRound] = useState(0);
  const held = useRef<Held | null>(null);
  const signedIn = useEffectEvent(onSignedIn);
  // biome-ignore lint/correctness/useExhaustiveDependencies: `round` re-arms the wait on purpose.
  useEffect(() => {
    if (!enabled) {
      return;
    }
    const mine: Held = { at: 0, controller: new AbortController(), fetched: false, options: null };
    held.current = mine;
    const { signal } = mine.controller;
    void (async () => {
      if (!(await conditionalAvailable()) || signal.aborted) {
        return;
      }
      setAvailable(true);
      const options = loginOptions();
      mine.options = options;
      mine.at = Date.now();
      try {
        await options;
        mine.fetched = true;
        if (signal.aborted) {
          return;
        }
        await signIn(queryClient, { mediation: "conditional", options, signal });
        signedIn();
      } catch (thrown) {
        if (signal.aborted) {
          return;
        }
        // The options are in hand, so a failure past the browser's prompt is the owner's to read. Unless the login
        // was never sent, it may have been posted with this challenge: it is spent, and the button must fetch its own.
        // A browser failure posted nothing.
        if (mine.fetched && !(isPlatformRefusal(thrown) || thrown instanceof WebauthnError)) {
          if (!(thrown instanceof AuthUnsendable)) {
            mine.options = null;
          }
          setTrouble(thrown);
        }
      }
    })();
    return () => {
      mine.controller.abort();
      if (held.current === mine) {
        held.current = null;
      }
    };
  }, [enabled, queryClient, round]);
  const take = useCallback((): Promise<LoginOptions> | undefined => {
    const mine = held.current;
    held.current = null;
    if (mine === null) {
      return undefined;
    }
    mine.controller.abort();
    return mine.fetched && mine.options !== null && Date.now() - mine.at < CHALLENGE_MS
      ? mine.options
      : undefined;
  }, []);
  const rearm = useCallback(() => {
    setTrouble(null);
    setRound((n) => n + 1);
  }, []);
  return { available, rearm, take, trouble };
}
