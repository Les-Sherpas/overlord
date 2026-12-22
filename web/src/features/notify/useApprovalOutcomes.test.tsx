import { userApprovalsQuery } from "@overlord/api/approvals/approvals";
import type { UserApproval } from "@overlord/api/client/types.gen";
import { nodeApprovalsQuery } from "@overlord/api/node/approvals";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, renderHook, waitFor } from "@testing-library/react";
import type { ReactNode } from "react";
import { expect, it, vi } from "vitest";
import { notifications } from "@/lib/notify";
import { useApprovalOutcomes } from "./useApprovalOutcomes";

it("posts consumption without claiming execution and keeps egress wording", async () => {
  const client = new QueryClient({ defaultOptions: { queries: { staleTime: Infinity } } });
  const ordinary: UserApproval = {
    argv: ["config", "set"],
    decided: null,
    id: 1,
    requested: "2026-12-15T10:00:00Z",
    requester: "Lead",
    requester_kind: "session",
    state: "approved",
    verb: "config set",
    why: "owner must approve",
    workspace: "/synthetic",
  };
  const egress: UserApproval = {
    ...ordinary,
    argv: ["lens", "weather", "sends to", "api.example.com"],
    id: 2,
    requester: "weather",
    requester_kind: "lens",
    state: "pending",
    verb: "egress secret",
  };
  client.setQueryData(nodeApprovalsQuery.queryKey, { approvals: [] });
  client.setQueryData(userApprovalsQuery.queryKey, { approvals: [ordinary, egress] });
  const notify = vi.spyOn(notifications, "notify").mockReturnValue(0);
  try {
    renderHook(useApprovalOutcomes, {
      wrapper: ({ children }: { readonly children: ReactNode }) => (
        <QueryClientProvider client={client}>{children}</QueryClientProvider>
      ),
    });
    expect(notify).not.toHaveBeenCalled();
    act(() => {
      client.setQueryData(userApprovalsQuery.queryKey, {
        approvals: [ordinary, egress].map(
          (approval): UserApproval => ({ ...approval, state: "used" }),
        ),
      });
    });
    await waitFor(() => expect(notify).toHaveBeenCalledTimes(2));
    expect(notify).toHaveBeenCalledWith({
      area: "Approvals",
      body: "The one-time approval was consumed. The execution result is not known here.",
      cause: "agent",
      key: "user:1:used",
      kind: "info",
      session: "Lead",
      title: "config set #1: consumed",
    });
    expect(notify).toHaveBeenCalledWith({
      area: "Approvals",
      body: "Allowed: it uses this secret for this host from now on. Remove it from the lens's or plugin's Network list to stop it.",
      cause: "agent",
      key: "user:2:used",
      kind: "success",
      title: "egress secret #2: allowed",
    });
  } finally {
    notify.mockRestore();
  }
});
