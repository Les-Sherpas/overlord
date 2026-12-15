import type { UserApproval } from "@overlord/api/client/types.gen";
import { describe, expect, it } from "vitest";
import { userApprovalCards, userApprovalCardView } from "./approvals";

function approval(over: Partial<UserApproval> = {}): UserApproval {
  return {
    argv: ["merge", "admin", "ask", "--repo", "o/r", "--pr", "7", "--session", "Ann"],
    decided: null,
    id: 1,
    requested: "2026-12-15T09:59:00Z",
    requester: "Lead",
    requester_kind: "session",
    state: "pending",
    verb: "merge admin ask",
    why: "an admin merge past the base branch policy is the user's yes",
    workspace: "/w",
    ...over,
  };
}

describe("userApprovalCardView", () => {
  it("shows the exact call and who asked, and is open while it waits", () => {
    const card = userApprovalCardView(approval());
    expect(card.command).toBe("overlord merge admin ask --repo o/r --pr 7 --session Ann");
    expect(card.requester).toBe("Lead");
    expect(card.open).toBe(true);
    expect(card.outcome).toBeNull();
  });

  it("names a client token and the bearer rather than a session", () => {
    expect(userApprovalCardView(approval({ requester_kind: "user" })).requester).toBe(
      "A client token of yours",
    );
    expect(userApprovalCardView(approval({ requester_kind: "overlordd" })).requester).toBe(
      "overlordd's bearer token",
    );
  });

  it("is closed once answered and says what came of it", () => {
    const denied = userApprovalCardView(
      approval({ decided: "2026-12-15T10:00:00Z", state: "denied" }),
    );
    expect(denied.open).toBe(false);
    expect(denied.outcome).toBe("Denied. It did not run.");
  });
});

describe("userApprovalCards", () => {
  it("lists the workspace's sessions' requests and the tokens' ones in the workspace or naming none", () => {
    const all = [
      approval({ id: 1, requester: "Lead" }),
      approval({ id: 2, requester: "Ann" }),
      approval({ id: 3, requester: "the user", requester_kind: "user" }),
      approval({ id: 4, requester: "the user", requester_kind: "user", workspace: "/other" }),
      approval({ id: 5, requester: "overlordd", requester_kind: "overlordd", workspace: "" }),
      approval({ id: 6, requester: "Zed", workspace: "/other" }),
    ];
    expect(
      userApprovalCards(all, { project: "/w", sessions: ["Lead", "Ann"] }).map((c) => c.id),
    ).toEqual([1, 2, 3, 5]);
    expect(
      userApprovalCards(all, { project: "/other", sessions: ["Zed"] }).map((c) => c.id),
    ).toEqual([4, 5, 6]);
  });

  it("shows only what still waits: an answered approval leaves the Brief", () => {
    const chat = { project: "/w", sessions: ["Lead"] };
    const all = [
      approval({ id: 1 }),
      approval({ decided: "2026-12-15T10:00:00Z", id: 2, state: "used" }),
      approval({ id: 3, state: "approved" }),
      approval({ id: 4, state: "denied" }),
      approval({ id: 5, state: "expired" }),
    ];
    expect(userApprovalCards(all, chat).map((c) => c.id)).toEqual([1]);
  });
});
