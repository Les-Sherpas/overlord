import { userApprovalsQuery } from "@overlord/api/approvals/approvals";
import { nodeApprovalsQuery } from "@overlord/api/node/approvals";
import { approvalOutcomes, type LiveApprovals } from "@overlord/core/approvals/outcomes";
import { useQuery } from "@tanstack/react-query";
import { useEffect, useRef } from "react";
import { notifications } from "@/lib/notify";
import { notifyUiText } from "./notify.i18n";

/**
 * An approval leaves its chat once answered; what came of it ("It ran, once.", "Denied.") is posted to the centre here,
 * once per approval and state, never for what was already answered when the page loaded.
 */
export function useApprovalOutcomes(): void {
  const users = useQuery(userApprovalsQuery).data?.approvals;
  const nodes = useQuery(nodeApprovalsQuery).data?.approvals;
  const live = useRef<LiveApprovals | null>(null);
  useEffect(() => {
    if (users === undefined || nodes === undefined) {
      return;
    }
    const next = approvalOutcomes(live.current, users, nodes);
    live.current = next.live;
    for (const outcome of next.outcomes) {
      notifications.notify({
        area: notifyUiText("approvals"),
        body: outcome.body,
        cause: "agent",
        key: outcome.key,
        kind: outcome.kind,
        ...(outcome.session === undefined ? {} : { session: outcome.session }),
        title: outcome.title,
      });
    }
  }, [users, nodes]);
}
