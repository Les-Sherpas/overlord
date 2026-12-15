import type { MimicState } from "@overlord/api/client/types.gen";
import { messageOf } from "@overlord/api/errors";
import { mimicQuery } from "@overlord/api/settings/mimic";
import { useQuery } from "@tanstack/react-query";
import { AGE_STEP_MS, useNowEvery } from "../now";
import { ago } from "../time";

type Status = MimicState["status"];

/** How each state reads: its badge, its sentence, and what to do about it when there is something to do. */
const STATES: Record<
  Status,
  {
    readonly badge: string;
    readonly tone: "ok" | "destructive";
    readonly says: string;
    readonly fix: string | null;
  }
> = {
  running: {
    badge: "Running",
    tone: "ok",
    says: "Mimic answers with its key. Every model call of overlord and of its sessions goes through it.",
    fix: null,
  },
  unreachable: {
    badge: "Not answering",
    tone: "destructive",
    says: "Mimic does not answer at its address, or refuses its key: sessions' turns and overlord's own model calls fail until it does.",
    fix: "Start Mimic, or fix its address or key above; sessions go on by themselves once it answers.",
  },
  "no-account": {
    badge: "No Claude account",
    tone: "destructive",
    says: "Mimic answers with its key, but has no Claude account connected: no model call can be made until one is.",
    fix: "Connect a Claude account below.",
  },
  "not-configured": {
    badge: "Not set up",
    tone: "destructive",
    says: "No model call can be made until overlord knows where Mimic is.",
    fix: "Set Mimic's address and key above.",
  },
};

/** Mimic's own flags worth saying, when it reported them. */
function flags(state: MimicState): string[] {
  return [
    state.restoring === true ? "Restoring its accounts" : null,
    state.poolLocked === true ? "Account pool locked" : null,
    state.fallbackReady === false ? "No fallback account ready" : null,
  ].filter((f): f is string => f !== null);
}

/** What the Mimic card shows: the read's failure, nothing yet, or Mimic's state with how it reads. */
export type MimicCardView =
  | { readonly kind: "failed"; readonly message: string }
  | { readonly kind: "loading" }
  | {
      readonly kind: "ready";
      readonly state: MimicState;
      readonly look: (typeof STATES)[Status];
      readonly flags: readonly string[];
      readonly checked: string;
    };

/**
 * The Models page's Mimic card: where Mimic is, whether it answers with its key, the models it lists, when it was last
 * read, and what to do when it does not answer.
 */
export function useMimicCard(project: string): MimicCardView {
  const read = useQuery(mimicQuery(project));
  const now = useNowEvery(AGE_STEP_MS);
  if (read.error !== null) {
    return { kind: "failed", message: `Mimic's state could not be read: ${messageOf(read.error)}` };
  }
  const state = read.data;
  if (state === undefined) {
    return { kind: "loading" };
  }
  return {
    checked: `Checked ${ago(state.checkedAt, now) || "just now"}`,
    flags: flags(state),
    kind: "ready",
    look: STATES[state.status],
    state,
  };
}
