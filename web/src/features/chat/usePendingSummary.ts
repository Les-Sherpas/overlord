import { userApprovalsQuery } from "@overlord/api/approvals/approvals";
import { nodeApprovalsQuery } from "@overlord/api/node/approvals";
import type { Vocab } from "@overlord/api/vocab";
import { userApprovalCards } from "@overlord/core/approvals/approvals";
import { needsCount, needsLine } from "@overlord/core/home/needs";
import { useNeeds } from "@overlord/core/home/useNeeds";
import { approvalCards } from "@overlord/core/node/approval";
import { word } from "@overlord/core/vocab";
import { useQuery } from "@tanstack/react-query";

/**
 * How many items wait on the owner over this chat's composer and the one line that says who: the chat's own
 * unanswered questions, the approvals still waiting and, on the main session's chat, the workspace's strip (every
 * open question, the sessions stopped or stalled). Read from the caches the shell keeps.
 */
export function usePendingSummary({
  main,
  project,
  session,
  ownAsks,
  vocab,
}: {
  readonly main: boolean;
  readonly project: string;
  readonly session: string;
  /** The chat's own unanswered questions (a worker's chat; the main session's are in the strip). */
  readonly ownAsks: number;
  readonly vocab: Vocab;
}): { readonly count: number; readonly line: string } {
  const needs = useNeeds(project);
  const users = useQuery(userApprovalsQuery).data?.approvals ?? [];
  const nodes = useQuery(nodeApprovalsQuery).data?.approvals ?? [];
  const approvals =
    userApprovalCards(users, { main, project, session }).length +
    approvalCards(nodes, session).length;
  const parts: string[] = [];
  let count = approvals;
  if (main && needs !== null) {
    count += needsCount(needs.needs);
    if (needsCount(needs.needs) > 0) {
      parts.push(needsLine(needs.needs, vocab));
    }
  } else if (ownAsks > 0) {
    count += ownAsks;
    parts.push(`${ownAsks} ${word(vocab, "ask", { count: ownAsks })}`);
  }
  if (approvals > 0) {
    parts.push(`${approvals} ${approvals === 1 ? "approval" : "approvals"}`);
  }
  return { count, line: parts.join(" · ") };
}
