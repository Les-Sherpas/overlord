import type { Vocab } from "@overlord/api/vocab";
import { useUserApprovalCards } from "@overlord/core/approvals/approvals";
import { useNodeApprovalCards } from "@overlord/core/node/approval";
import { approvalItem, askItem } from "@overlord/core/questions/useQuestionItems";
import {
  askerName,
  nodeApprovalRef,
  type QuestionsWaiting,
  userApprovalRef,
} from "@overlord/core/questions/waiting";
import { ApprovalRow } from "./ApprovalRow";
import { AskAnswerRow } from "./AskAnswerRow";

/**
 * What waits on the owner, as the Questions button's list: the asks (the main session's first), then the approvals,
 * each oldest first, one row each, every ask answered in its row. `pointed` is the ask the list was opened at.
 */
export function QuestionsList({
  main,
  now,
  pointed,
  project,
  sessions,
  vocab,
  waiting,
}: {
  readonly main: string | null;
  readonly now: number;
  readonly pointed: number | null;
  readonly project: string;
  readonly sessions: readonly string[];
  readonly vocab: Vocab;
  readonly waiting: QuestionsWaiting;
}) {
  const users = useUserApprovalCards({ project, sessions });
  const nodes = useNodeApprovalCards(sessions);
  if (waiting.count === 0) {
    return <p className="px-3 py-4 text-sm text-muted-foreground">Nothing waits on you.</p>;
  }
  return (
    <ul className="flex min-w-0 shrink-0 flex-col">
      {waiting.asks.map((ask) => (
        <AskAnswerRow
          ask={ask}
          asker={askerName(ask.session, main, vocab, ask.slug)}
          item={askItem(ask, main, vocab, now)}
          key={`ask:${ask.id}`}
          now={now}
          pointed={ask.id === pointed}
        />
      ))}
      {users.cards.map((card) => {
        const ref = userApprovalRef(card);
        const requested = waiting.requested.get(ref) ?? null;
        return (
          <ApprovalRow
            approveLabel="Approve"
            asker={card.requester}
            command={card.command}
            deciding={users.deciding === card.id}
            failure={users.failure?.id === card.id ? users.failure.message : null}
            item={approvalItem(card, { asker: card.requester, now, ref, requested })}
            key={`user:${card.id}`}
            now={now}
            onApprove={() => void users.approve(card)}
            onDeny={() => void users.deny(card)}
            requested={requested}
          />
        );
      })}
      {nodes.cards.map((card) => {
        const ref = nodeApprovalRef(card);
        const requested = waiting.requested.get(ref) ?? null;
        return (
          <ApprovalRow
            approveLabel="Approve and run"
            asker={card.session}
            command={card.command}
            deciding={nodes.deciding === card.key}
            deniable={card.deniable}
            failure={nodes.failure?.key === card.key ? nodes.failure.message : null}
            item={approvalItem(card, { asker: card.session, now, ref, requested })}
            key={`node:${card.key}`}
            now={now}
            onApprove={() => void nodes.approve(card)}
            onDeny={() => void nodes.deny(card)}
            requested={requested}
          />
        );
      })}
    </ul>
  );
}
