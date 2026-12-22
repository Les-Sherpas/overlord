import type { NodeApproval, UserApproval } from "@overlord/api/client/types.gen";
import { describe, expect, it } from "vitest";
import { approvalOutcomes } from "./outcomes";

function user(over: Partial<UserApproval> = {}): UserApproval {
  return {
    argv: ["merge", "admin", "ask"],
    decided: null,
    id: 3,
    requested: "2026-12-15T09:59:00Z",
    requester: "Lead",
    requester_kind: "session",
    state: "pending",
    verb: "merge admin ask",
    why: "the user's yes",
    workspace: "/w",
    ...over,
  };
}

function node(over: Partial<NodeApproval> = {}): NodeApproval {
  return {
    command: "brew install jq",
    command_sha256: "ab".repeat(32),
    decided: null,
    node: "nd_1",
    node_name: "laptop",
    request: "ap_1",
    requested: "2026-12-15T09:59:00Z",
    run_sent: false,
    script_sha256: null,
    session: "Wren",
    state: "pending",
    why: "needs jq",
    ...over,
  };
}

describe("approvalOutcomes", () => {
  it("reports a later refusal even after displaying the node's receipt", () => {
    const waiting = approvalOutcomes(null, [], [node()]);
    const sent = approvalOutcomes(waiting.live, [], [node({ state: "approved" })]);
    expect(sent.outcomes.map((o) => o.key)).toEqual(["node:nd_1/ap_1:approved"]);
    const refused = approvalOutcomes(sent.live, [], [node({ state: "refused" })]);
    expect(refused.outcomes.map((o) => [o.key, o.kind, o.body])).toEqual([
      [
        "node:nd_1/ap_1:refused",
        "warning",
        "laptop refused the run. It did not run on this answer.",
      ],
    ]);
    expect(approvalOutcomes(refused.live, [], [node({ state: "refused" })]).outcomes).toEqual([]);
  });

  it("reports local cancellation after the node's receipt without saying the command ran", () => {
    const waiting = approvalOutcomes(null, [], [node()]);
    const sent = approvalOutcomes(waiting.live, [], [node({ state: "approved" })]);
    const cancelled = approvalOutcomes(sent.live, [], [node({ state: "cancelled" })]);
    expect(cancelled.outcomes.map((o) => [o.key, o.kind, o.body])).toEqual([
      [
        "node:nd_1/ap_1:cancelled",
        "info",
        "Local confirmation on laptop did not complete. The command did not run.",
      ],
    ]);
    expect(approvalOutcomes(cancelled.live, [], [node({ state: "cancelled" })]).outcomes).toEqual(
      [],
    );
  });

  it("tells what came of an approval that was waiting and has been answered", () => {
    const waiting = approvalOutcomes(null, [user()], [node()]);
    expect([...waiting.live.keys()]).toEqual(["user:3", "node:nd_1/ap_1"]);
    const answered = approvalOutcomes(
      waiting.live,
      [user({ state: "used" })],
      [node({ state: "denied" })],
    );
    expect(answered.outcomes.map((o) => [o.key, o.kind, o.body])).toEqual([
      [
        "user:3:used",
        "info",
        "The one-time approval was consumed. The execution result is not known here.",
      ],
      ["node:nd_1/ap_1:denied", "info", "Denied. It will not run."],
    ]);
    expect(answered.outcomes[0]).toMatchObject({
      session: "Lead",
      title: "merge admin ask #3: consumed",
    });
    expect(answered.live.size).toBe(0);
  });

  it("waits for the end: an approval just approved is still moving, and a node's sending is no outcome", () => {
    const waiting = approvalOutcomes(null, [user()], [node()]);
    const moving = approvalOutcomes(
      waiting.live,
      [user({ state: "approved" })],
      [node({ state: "approving" })],
    );
    expect(moving.outcomes).toEqual([]);
    expect([...moving.live.entries()]).toEqual([
      ["user:3", "approved"],
      ["node:nd_1/ap_1", "approving"],
    ]);
    const ran = approvalOutcomes(
      moving.live,
      [user({ state: "used" })],
      [node({ state: "approved" })],
    );
    expect(ran.outcomes.map((o) => o.key)).toEqual(["user:3:used", "node:nd_1/ap_1:approved"]);
  });

  it("tells a lens's allowed secret as a success, tied to no session", () => {
    const ask = (state: UserApproval["state"]) =>
      user({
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
        id: 9,
        requester: "weather",
        requester_kind: "lens",
        state,
        verb: "egress secret",
      });
    const waiting = approvalOutcomes(null, [ask("pending")], []);
    const answered = approvalOutcomes(waiting.live, [ask("used")], []);
    expect(answered.outcomes).toMatchObject([
      {
        key: "user:9:used",
        kind: "success",
        session: undefined,
        title: "egress secret #9: allowed",
      },
    ]);
  });
});
