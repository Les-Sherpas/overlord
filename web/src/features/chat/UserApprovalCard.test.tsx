import type { UserApproval } from "@overlord/api/client/types.gen";
import { userApprovalCardView } from "@overlord/core/approvals/approvals";
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { UserApprovalCardView } from "./UserApprovalCard";

function approval(over: Partial<UserApproval> = {}): UserApproval {
  return {
    argv: ["rule", "set", "--id", "quiet", "--text", "be loud"],
    decided: null,
    id: 4,
    requested: "2026-12-15T09:59:00Z",
    requester: "Lead",
    requester_kind: "session",
    state: "pending",
    verb: "rule set",
    why: "a rule reaches every session's prompt",
    workspace: "/w",
    ...over,
  };
}

describe("UserApprovalCardView", () => {
  it("shows the exact call, who asked and why, and answers with Approve or Deny", async () => {
    const onApprove = vi.fn();
    const onDeny = vi.fn();
    render(
      <UserApprovalCardView
        card={userApprovalCardView(approval())}
        deciding={false}
        failure={null}
        onApprove={onApprove}
        onDeny={onDeny}
      />,
    );
    expect(screen.getByLabelText("Call").textContent).toBe(
      "overlord rule set --id quiet --text be loud",
    );
    expect(screen.getByText("a rule reaches every session's prompt")).toBeDefined();
    await userEvent.click(screen.getByRole("button", { name: "Approve" }));
    await userEvent.click(screen.getByRole("button", { name: "Deny" }));
    expect(onApprove).toHaveBeenCalledOnce();
    expect(onDeny).toHaveBeenCalledOnce();
  });

  it("offers no answer once decided", () => {
    render(
      <UserApprovalCardView
        card={userApprovalCardView(approval({ decided: "2026-12-15T10:00:00Z", state: "used" }))}
        deciding={false}
        failure={null}
        onApprove={vi.fn()}
        onDeny={vi.fn()}
      />,
    );
    expect(screen.queryByRole("button")).toBeNull();
    expect(screen.getByRole("status").textContent).toBe("It ran, once.");
  });
});
