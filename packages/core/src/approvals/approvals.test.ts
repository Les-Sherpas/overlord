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

  it("keeps multiword, empty, quoted and redacted arguments separate", () => {
    const card = userApprovalCardView(
      approval({ argv: ["config", "set", "two words", "", 'say "hi"\\n', "[secret]"] }),
    );
    expect(card.command).toBe(
      String.raw`overlord config set "two words" "" "say \"hi\"\\n" "[secret]"`,
    );
  });

  it("reports consumption, not the execution result", () => {
    const card = userApprovalCardView(approval({ state: "used" }));
    expect(card.status).toEqual({ tone: "info", word: "Consumed" });
    expect(card.outcome).toBe(
      "The one-time approval was consumed. The execution result is not known here.",
    );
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

describe("a lens's or plugin's ask to use a secret", () => {
  const ask = (over: Partial<UserApproval> = {}) =>
    approval({
      argv: [
        "lens",
        "weather",
        "sends",
        "op://P/W/key",
        "to",
        "api.example.com",
        "as",
        "query appid",
      ],
      requester: "weather",
      requester_kind: "lens",
      verb: "egress secret",
      why: "weather calls api.example.com with a secret",
      ...over,
    });

  it("names the lens and shows the words it asks, not an overlord call", () => {
    const card = userApprovalCardView(ask());
    expect(card.title).toBe("Let lens weather use a secret?");
    expect(card.requester).toBe("Lens weather");
    expect(card.command).toBe("lens weather sends op://P/W/key to api.example.com as query appid");
    const plugin = userApprovalCardView(
      ask({ requester: "notes@overlord", requester_kind: "plugin" }),
    );
    expect(plugin.title).toBe("Let plugin notes@overlord use a secret?");
    expect(plugin.requester).toBe("Plugin notes@overlord");
  });

  it("says allowing is for good, whether the row reads used or approved, and denying refuses it", () => {
    const allowed =
      "Allowed: it uses this secret for this host from now on. Remove it from the lens's or plugin's Network list to stop it.";
    expect(userApprovalCardView(ask({ state: "used" })).outcome).toBe(allowed);
    expect(userApprovalCardView(ask({ state: "approved" })).outcome).toBe(allowed);
    expect(userApprovalCardView(ask({ state: "denied" })).outcome).toBe(
      "Denied: it cannot use this secret for this host.",
    );
  });

  it("lists only the workspace's own, never one that names none", () => {
    const all = [
      ask({ id: 1 }),
      ask({ id: 2, workspace: "/other" }),
      ask({ id: 3, requester_kind: "plugin", workspace: "" }),
    ];
    expect(userApprovalCards(all, { project: "/w", sessions: [] }).map((c) => c.id)).toEqual([1]);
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
