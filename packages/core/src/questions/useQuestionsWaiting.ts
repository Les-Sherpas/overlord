import { userApprovalsQuery } from "@overlord/api/approvals/approvals";
import { nodeApprovalsQuery } from "@overlord/api/node/approvals";
import { snapshotQuery } from "@overlord/api/snapshot";
import type { Vocab } from "@overlord/api/vocab";
import { useQuery } from "@tanstack/react-query";
import { type QuestionsWaiting, questionsWaiting } from "./waiting";

/**
 * What waits on the owner as a question in `project`'s workspace (every open ask, every approval still waiting) and the
 * workspace's words, null until the snapshot is read. Stopped and stalled sessions are not questions: the dashboard's
 * tasks card shows them.
 */
export function useQuestionsWaiting(
  project: string,
  main: string | null,
): (QuestionsWaiting & { readonly vocab: Vocab }) | null {
  const panel = useQuery(snapshotQuery(project)).data;
  const users = useQuery(userApprovalsQuery).data?.approvals ?? [];
  const nodes = useQuery(nodeApprovalsQuery).data?.approvals ?? [];
  if (panel === undefined) {
    return null;
  }
  return { ...questionsWaiting({ main, nodes, panel, project, users }), vocab: panel.vocab };
}
