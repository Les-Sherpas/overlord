import type { AskJson } from "@overlord/api/client/types.gen";
import type { Vocab } from "@overlord/api/vocab";
import type { UserApprovalCard } from "@overlord/core/approvals/approvals";
import type { DashboardItem } from "@overlord/core/dashboard/items";
import { askEntryId, nodeApprovalEntryId, userApprovalEntryId } from "@overlord/core/dock/readers";
import type { ApprovalCardView } from "@overlord/core/node/approval";
import { approvalItem, askItem } from "@overlord/core/questions/useQuestionItems";
import {
  askerName,
  nodeApprovalRef,
  type QuestionsWaiting,
  userApprovalRef,
} from "@overlord/core/questions/waiting";
import type { ReaderEntry, ReaderGroup } from "@/features/readers/ReaderPush";

/** The two groups of the list: what sessions ask, then what they ask to run. */
export const QUESTION_GROUPS: readonly ReaderGroup[] = [
  { heading: "ASKS", key: "asks" },
  { heading: "APPROVALS", key: "approvals" },
];

/** What every entry carries: who asks, since when, and the citable item the Cite button sends. */
type EntryFacts = {
  /** Who asks as the row names them ("main session", "Ann · billing-v2"). */
  readonly asker: string;
  readonly item: DashboardItem;
  /** When it was asked (ISO), null when unknown. */
  readonly requested: string | null;
};

/** One thing that waits on the owner, as the push frame lists it: an ask, a user approval or a node approval. */
export type QuestionEntry = ReaderEntry &
  EntryFacts &
  (
    | { readonly kind: "ask"; readonly ask: AskJson }
    | { readonly kind: "user"; readonly card: UserApprovalCard }
    | { readonly kind: "node"; readonly card: ApprovalCardView }
  );

/** The text the filter matches: who, the ticket, the title. */
function filterTextOf(asker: string, title: string): string {
  return `${asker} ${title}`.toLowerCase();
}

/**
 * Everything that waits on `waiting` as entries in display order: the asks (the main session's first), then the user
 * approvals, then the nodes' approvals, each oldest first. Entry ids are `askEntryId`, `userApprovalEntryId` and
 * `nodeApprovalEntryId`.
 */
export function questionEntries({
  waiting,
  main,
  vocab,
  now,
}: {
  readonly waiting: QuestionsWaiting;
  readonly main: string | null;
  readonly vocab: Vocab;
  readonly now: number;
}): readonly QuestionEntry[] {
  const asks = waiting.asks.map((ask): QuestionEntry => {
    const asker = askerName(ask.session, main, vocab, ask.slug);
    const item = askItem(ask, main, vocab, now);
    return {
      ask,
      asker,
      filterText: filterTextOf(asker, item.title),
      group: "asks",
      id: askEntryId(ask.id),
      item,
      kind: "ask",
      requested: ask.created,
    };
  });
  const users = waiting.users.map((card): QuestionEntry => {
    const ref = userApprovalRef(card);
    const requested = waiting.requested.get(ref) ?? null;
    return {
      asker: card.requester,
      card,
      filterText: filterTextOf(card.requester, card.title),
      group: "approvals",
      id: userApprovalEntryId(card.id),
      item: approvalItem(card, { asker: card.requester, now, ref, requested }),
      kind: "user",
      requested,
    };
  });
  const nodes = waiting.nodes.map((card): QuestionEntry => {
    const ref = nodeApprovalRef(card);
    const requested = waiting.requested.get(ref) ?? null;
    return {
      asker: card.session,
      card,
      filterText: filterTextOf(card.session, card.title),
      group: "approvals",
      id: nodeApprovalEntryId(card.key),
      item: approvalItem(card, { asker: card.session, now, ref, requested }),
      kind: "node",
      requested,
    };
  });
  return [...asks, ...users, ...nodes];
}
