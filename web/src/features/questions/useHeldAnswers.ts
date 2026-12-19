import { useDecideUserApproval } from "@overlord/api/approvals/approvals";
import type { AskAnswerBody } from "@overlord/api/asks/answer";
import type { AskJson } from "@overlord/api/client/types.gen";
import { messageOf } from "@overlord/api/errors";
import { useDecideNodeApproval } from "@overlord/api/node/approvals";
import { snapshotQuery } from "@overlord/api/snapshot";
import type { UserApprovalCard } from "@overlord/core/approvals/approvals";
import { askEntryId, nodeApprovalEntryId, userApprovalEntryId } from "@overlord/core/dock/readers";
import { answerAskOrThrow } from "@overlord/core/home/answerAsk";
import type { ApprovalCardView } from "@overlord/core/node/approval";
import { useQueryClient } from "@tanstack/react-query";
import { holdAnswer } from "@/features/readers/heldAnswers";

/** What the Questions tab does to answer: every one is held for `ANSWER_HOLD_MS` with an Undo (`holdAnswer`). */
export type HeldAnswers = {
  /** Holds an ask's answer: `send` runs after the hold, then the snapshot is read again so the ask is really gone. */
  readonly holdAsk: (ask: Pick<AskJson, "id">, label: string, send: () => Promise<unknown>) => void;
  /** Holds `body` as the answer to `ask`; a refusal is thrown with what the session's state makes of it. */
  readonly answer: (ask: AskJson, label: string, body: AskAnswerBody) => void;
  readonly decideUser: (card: UserApprovalCard, approve: boolean) => void;
  readonly decideNode: (card: ApprovalCardView, approve: boolean) => void;
};

/**
 * The Questions tab's answers on `project`'s workspace. A send that fails rejects with the reason in words, which the
 * hold records on the entry (`useHeldFailure`) and the reader shows.
 */
export function useHeldAnswers(project: string): HeldAnswers {
  const queryClient = useQueryClient();
  const decideUser = useDecideUserApproval();
  const decideNode = useDecideNodeApproval();
  const refresh = () =>
    queryClient.invalidateQueries({ queryKey: snapshotQuery(project).queryKey });
  const reasoned = async (run: () => Promise<unknown>): Promise<void> => {
    try {
      await run();
    } catch (thrown) {
      throw new Error(messageOf(thrown));
    }
  };
  const holdAsk: HeldAnswers["holdAsk"] = (ask, label, send) =>
    holdAnswer({
      id: askEntryId(ask.id),
      label,
      send: () =>
        reasoned(async () => {
          await send();
          await refresh();
        }),
      tab: "questions",
    });
  return {
    answer: (ask, label, body) => holdAsk(ask, label, () => answerAskOrThrow(ask, body)),
    decideNode: (card, approve) =>
      holdAnswer({
        id: nodeApprovalEntryId(card.key),
        label: `${approve ? "Approved" : "Denied"}: ${card.title}`,
        send: () =>
          reasoned(() =>
            decideNode.mutateAsync({
              answer: approve
                ? { commandSha256: card.commandDigest.full, decision: "approve" }
                : { decision: "deny" },
              approval: { node: card.node, request: card.request },
            }),
          ),
        tab: "questions",
      }),
    decideUser: (card, approve) =>
      holdAnswer({
        id: userApprovalEntryId(card.id),
        label: `${approve ? "Approved" : "Denied"}: ${card.title}`,
        send: () => reasoned(() => decideUser.mutateAsync({ approve, id: card.id })),
        tab: "questions",
      }),
    holdAsk,
  };
}
