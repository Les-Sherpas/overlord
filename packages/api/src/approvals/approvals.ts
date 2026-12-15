import { queryOptions, useMutation, useQueryClient } from "@tanstack/react-query";
import { getApiApprovalsQueryKey } from "../client/@tanstack/react-query.gen";
import { getApiApprovals, postApiApprovalsById } from "../client/sdk.gen";
import { sdkQuery } from "../query";

/**
 * The verbs acting for the user that a session, a client token or the bearer asked to run (`GET /api/approvals`):
 * the change stream's `approvals` topic reads them again whenever one is asked, answered or used.
 */
export const userApprovalsQuery = queryOptions(
  sdkQuery(getApiApprovals, getApiApprovalsQueryKey)(),
);

/**
 * Answers an approval (`POST /api/approvals/{id}`), then reads the approvals again whatever came of it. A refusal
 * (answered already, not the signed-in panel) rejects with overlordd's `{error}` body.
 */
export function useDecideUserApproval() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async ({ id, approve }: { readonly id: number; readonly approve: boolean }) => {
      const out = await postApiApprovalsById({
        body: { decision: approve ? "approve" : "deny" },
        path: { id },
        throwOnError: true,
      });
      return out.data;
    },
    onSettled: () => queryClient.invalidateQueries({ queryKey: userApprovalsQuery.queryKey }),
  });
}
