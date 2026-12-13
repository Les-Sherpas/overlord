import { queryOptions, useMutation, useQueryClient } from "@tanstack/react-query";
import { getApiNodeApprovalsQueryKey } from "../client/@tanstack/react-query.gen";
import { getApiNodeApprovals, postApiNodeApprovalsByNodeByRequest } from "../client/sdk.gen";
import type { NodeApproval } from "../client/types.gen";
import { sdkQuery } from "../query";

/**
 * The machine changes the nodes' sessions asked for (`GET /api/node-approvals`): the change stream's `node-approvals`
 * topic reads it again whenever a request comes or a decision moves one.
 */
export const nodeApprovalsQuery = queryOptions(
  sdkQuery(getApiNodeApprovals, getApiNodeApprovalsQueryKey)(),
);

/** The user's answer to a request: an approval names the digest of the command the card showed. */
export type ApprovalAnswer =
  | { readonly decision: "approve"; readonly commandSha256: string }
  | { readonly decision: "deny" };

/**
 * Answers a request (`POST /api/node-approvals/{node}/{request}`), then reads the requests again whatever came of it.
 * A refusal (decided already, an unreachable node) rejects with overlordd's `{error}` body.
 */
export function useDecideNodeApproval() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async ({
      approval,
      answer,
    }: {
      readonly approval: Pick<NodeApproval, "node" | "request">;
      readonly answer: ApprovalAnswer;
    }) => {
      const body =
        answer.decision === "approve"
          ? { command_sha256: answer.commandSha256, decision: "approve" as const }
          : { decision: "deny" as const };
      const out = await postApiNodeApprovalsByNodeByRequest({
        body,
        path: { node: approval.node, request: approval.request },
        throwOnError: true,
      });
      return out.data;
    },
    onSettled: () => queryClient.invalidateQueries({ queryKey: nodeApprovalsQuery.queryKey }),
  });
}
