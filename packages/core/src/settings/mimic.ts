import type { MimicState } from "@overlord/api/client/types.gen";
import { messageOf } from "@overlord/api/errors";
import { mimicQuery } from "@overlord/api/settings/mimic";
import { useQuery } from "@tanstack/react-query";
import { AGE_STEP_MS, useNowEvery } from "../now";
import { ago } from "../time";
import { mimicText } from "./mimic.i18n";

type Status = MimicState["status"];

type Look = {
  readonly badge: string;
  readonly tone: "ok" | "destructive";
  readonly says: string;
  readonly fix: string | null;
};

/** How each state reads: its badge, its sentence, and what to do about it when there is something to do. */
function lookOf(status: Status): Look {
  switch (status) {
    case "running":
      return {
        badge: mimicText("runningBadge"),
        fix: null,
        says: mimicText("runningSays"),
        tone: "ok",
      };
    case "unreachable":
      return {
        badge: mimicText("notAnsweringBadge"),
        fix: mimicText("notAnsweringFix"),
        says: mimicText("notAnsweringSays"),
        tone: "destructive",
      };
    case "no-account":
      return {
        badge: mimicText("noAccountBadge"),
        fix: mimicText("noAccountFix"),
        says: mimicText("noAccountSays"),
        tone: "destructive",
      };
    case "not-configured":
      return {
        badge: mimicText("notConfiguredBadge"),
        fix: mimicText("notConfiguredFix"),
        says: mimicText("notConfiguredSays"),
        tone: "destructive",
      };
  }
}

/** Mimic's own flags worth saying, when it reported them. */
function flags(state: MimicState): string[] {
  return [
    state.restoring === true ? mimicText("restoring") : null,
    state.poolLocked === true ? mimicText("accountPoolLocked") : null,
    state.fallbackReady === false ? mimicText("noFallbackReady") : null,
  ].filter((f): f is string => f !== null);
}

/** What the Mimic card shows: the read's failure, nothing yet, or Mimic's state with how it reads. */
export type MimicCardView =
  | { readonly kind: "failed"; readonly message: string }
  | { readonly kind: "loading" }
  | {
      readonly kind: "ready";
      readonly state: MimicState;
      readonly look: Look;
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
    return { kind: "failed", message: mimicText("readFailed", { error: messageOf(read.error) }) };
  }
  const state = read.data;
  if (state === undefined) {
    return { kind: "loading" };
  }
  return {
    checked: mimicText("checked", { when: ago(state.checkedAt, now) || mimicText("justNow") }),
    flags: flags(state),
    kind: "ready",
    look: lookOf(state.status),
    state,
  };
}
