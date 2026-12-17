import type { AskJson } from "@overlord/api/client/types.gen";
import type { Vocab } from "@overlord/api/vocab";
import type { DashboardItem } from "../dashboard/items";
import { quickChoices } from "../home/needs";
import { inLanguage } from "../i18n/language";
import { AGE_STEP_MS, useNowEvery } from "../now";
import { instant, spanShort } from "../time";
import { questionItemsText } from "./useQuestionItems.i18n";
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
  const ms = instant(at);
  return ms === null
    ? null
    : questionItemsText("waiting", { span: spanShort(Math.max(0, now - ms)) });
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
  const choices = quickChoices(ask.html);
  const read = () => ({
    facts: facts(
      questionItemsText("asks", { asker: askerName(ask.session, main, vocab) }),
      waitingFor(ask.created, now),
      choices === null
        ? null
        : questionItemsText("choices", { list: choices.map((c) => c.label).join(" / ") }),
    ),
  });
  return {
    ...read(),
    kind: "question",
    quoted: inLanguage("en", read).facts,
    ref: askRef(ask),
    title: askProse(ask.html),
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
  const read = () =>
    facts(
      questionItemsText("asks", { asker }),
      waitingFor(requested, now),
      approval.command,
      approval.why,
    );
  return {
    facts: read(),
    kind: "approval",
    quoted: inLanguage("en", read),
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
