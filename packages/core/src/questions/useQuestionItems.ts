import type { AskJson } from "@overlord/api/client/types.gen";
import type { Vocab } from "@overlord/api/vocab";
import type { DashboardItem } from "../dashboard/items";
import { askChoices } from "../home/needs";
import { AGE_STEP_MS, useNowEvery } from "../now";
import { agoPast } from "../time";
import { useQuestionsWaiting } from "./useQuestionsWaiting";
import {
  askerName,
  askProse,
  askRef,
  nodeApprovalRef,
  type QuestionsWaiting,
  userApprovalRef,
} from "./waiting";

/** How long something has waited, as a fact says it: `waiting 2h`; empty for an unknown instant. */
function waitingFor(at: string | null, now: number): string | null {
  const age = agoPast(at, now);
  return age === "" ? null : `waiting ${age.replace(/ ago$/u, "")}`;
}

const facts = (...lines: readonly (string | null)[]) =>
  lines.filter((line): line is string => line !== null && line !== "");

/** One open ask as a citable item. */
export function askItem(
  ask: AskJson,
  main: string | null,
  vocab: Vocab,
  now: number,
): DashboardItem {
  const choices = askChoices(ask);
  return {
    facts: facts(
      `${askerName(ask.session, main, vocab)} asks`,
      waitingFor(ask.created, now),
      choices === null ? null : `choices: ${choices.map((c) => c.label).join(" / ")}`,
    ),
    kind: "question",
    ref: askRef(ask),
    title: ask.question?.title ?? askProse(ask.html),
  };
}

/** One approval waiting as a citable item: `asker` asks to run `command`, since `requested`. */
export function approvalItem(
  approval: { readonly title: string; readonly command: string; readonly why: string },
  {
    ref,
    asker,
    requested,
    now,
  }: {
    readonly ref: string;
    readonly asker: string;
    readonly requested: string | null;
    readonly now: number;
  },
): DashboardItem {
  return {
    facts: facts(`${asker} asks`, waitingFor(requested, now), approval.command, approval.why),
    kind: "approval",
    ref,
    title: approval.title,
  };
}

/** What waits on the owner as citable items: asks (`Q<id>`) in their order, then approvals (`A<id>`), oldest first. */
export function questionItems(
  waiting: QuestionsWaiting,
  main: string | null,
  vocab: Vocab,
  now: number,
): DashboardItem[] {
  return [
    ...waiting.asks.map((ask) => askItem(ask, main, vocab, now)),
    ...waiting.users.map((card) => {
      const ref = userApprovalRef(card);
      return approvalItem(card, {
        asker: card.requester,
        now,
        ref,
        requested: waiting.requested.get(ref) ?? null,
      });
    }),
    ...waiting.nodes.map((card) => {
      const ref = nodeApprovalRef(card);
      return approvalItem(card, {
        asker: card.session,
        now,
        ref,
        requested: waiting.requested.get(ref) ?? null,
      });
    }),
  ];
}

/** Every open ask and every waiting approval of `project`'s workspace as citable items; none until the snapshot is read. */
export function useQuestionItems(project: string, main: string | null): readonly DashboardItem[] {
  const now = useNowEvery(AGE_STEP_MS);
  const waiting = useQuestionsWaiting(project, main);
  return waiting === null ? [] : questionItems(waiting, main, waiting.vocab, now);
}
