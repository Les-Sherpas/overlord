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
import { ApprovalRow, AskRow } from "./QuestionRows";
import { questionsText } from "./questions.i18n";

/**
 * What waits on the owner, as the Questions button's list: the asks (the main session's first), then the approvals,
 * each oldest first, one row each. `onAnswer` runs as an ask's dialog opens, for the list to close behind it.
 */
export function QuestionsList({
  main,
  now,
  onAnswer,
  project,
  sessions,
  vocab,
  waiting,
}: {
  readonly main: string | null;
  readonly now: number;
  readonly onAnswer: () => void;
  readonly project: string;
  readonly sessions: readonly string[];
  readonly vocab: Vocab;
  readonly waiting: QuestionsWaiting;
}) {
  const users = useUserApprovalCards({ project, sessions });
  const nodes = useNodeApprovalCards(sessions);
  if (waiting.count === 0) {
    return <p className="px-3 py-4 text-sm text-muted-foreground">{questionsText("nothing")}</p>;
  }
  return (
    <ul className="flex min-w-0 flex-col">
      {waiting.asks.map((ask) => (
        <AskRow
          ask={ask}
          asker={askerName(ask.session, main, vocab)}
          item={askItem(ask, main, vocab, now)}
          // i18n-ignore: a React key
          key={`ask:${ask.id}`}
          now={now}
          onAnswer={onAnswer}
        />
      ))}
      {users.cards.map((card) => {
        const ref = userApprovalRef(card);
        const requested = waiting.requested.get(ref) ?? null;
        return (
          <ApprovalRow
            approveLabel={questionsText("approve")}
            asker={card.requester}
            command={card.command}
            deciding={users.deciding === card.id}
            failure={users.failure?.id === card.id ? users.failure.message : null}
            item={approvalItem(card, { asker: card.requester, now, ref, requested })}
            // i18n-ignore: a React key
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
            approveLabel={questionsText("approveAndRun")}
            asker={card.session}
            command={card.command}
            deciding={nodes.deciding === card.key}
            deniable={card.deniable}
            failure={nodes.failure?.key === card.key ? nodes.failure.message : null}
            item={approvalItem(card, { asker: card.session, now, ref, requested })}
            // i18n-ignore: a React key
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
