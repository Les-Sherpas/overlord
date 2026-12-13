// @vitest-environment jsdom
import type { NodeApproval } from "@overlord/api/client/types.gen";
import { setPlatform } from "@overlord/api/platform";
import { type Call, serve } from "@overlord/api/testing/fakeOverlordd";
import { testPlatform } from "@overlord/api/testing/platform";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, renderHook, waitFor } from "@testing-library/react";
import { createElement, type ReactNode } from "react";
import { beforeEach, describe, expect, it } from "vitest";
import { approvalCards, cardView, SETTLED_SHOWN_MS, useNodeApprovalCards } from "./approval";

const INSTALL = '/bin/bash -c "$(curl -fsSL https://brew.example/install.sh)"';
const DIGEST = "3f2a9c41d7e05b6a8c1f4e2d9b7a6c5e4d3c2b1a0f9e8d7c6b5a4f3e2d1c0b9a";
const SCRIPT = "a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e8f90";
const NOW = Date.parse("2026-12-13T09:00:00Z");

function approval(over: Partial<NodeApproval> = {}): NodeApproval {
  return {
    command: INSTALL,
    command_sha256: DIGEST,
    decided: null,
    node: "nd_7f3a",
    node_name: "laptop-demo",
    request: "ap_1",
    requested: "2026-12-13T08:59:00Z",
    run_sent: false,
    script_sha256: SCRIPT,
    session: "Wren",
    state: "pending",
    why: "Homebrew is not installed on this laptop",
    ...over,
  };
}

describe("an approval card", () => {
  it("shows the exact command, its digests cut short, why, and Approve and Deny while it waits", () => {
    const card = cardView(approval());
    expect(card.title).toBe("Run a command on laptop-demo?");
    expect(card.command).toBe(INSTALL);
    expect(card.commandDigest).toEqual({ full: DIGEST, short: "3f2a9c41d7e0" });
    expect(card.scriptDigest?.short).toBe("a1b2c3d4e5f6");
    expect(card.open).toBe(true);
    expect(card.outcome).toBeNull();
    expect(card.status).toEqual({ tone: "info", word: "Waiting for you" });
    expect(card.note).toContain("you type it on laptop-demo itself, never here");
    expect(card.note).toContain("Overlord never asks for it or carries it");
    expect(cardView(approval({ script_sha256: null })).scriptDigest).toBeNull();
  });

  it("says what came of a decision and offers no answer once decided", () => {
    for (const [state, word, says] of [
      ["approving", "Sending", "Sending the approval to laptop-demo"],
      ["approved", "Approved", "only if the command's digest still matches"],
      ["denied", "Denied", "It will not run"],
      ["refused", "Refused by the node", "It did not run on this answer"],
      ["cancelled", "Password cancelled", "what needed the password did not run"],
    ] as const) {
      const card = cardView(approval({ state }));
      expect(card.open).toBe(false);
      expect(card.status.word).toBe(word);
      expect(card.outcome).toContain(says);
      expect(card.title).toBe("Command on laptop-demo");
    }
  });

  it("offers no Deny once a run was sent that may have run, and says so", () => {
    const card = cardView(approval({ run_sent: true }));
    expect(card.open).toBe(true);
    expect(card.deniable).toBe(false);
    expect(card.outcome).toContain("it may have run");
    expect(cardView(approval()).deniable).toBe(true);
  });

  it("lists one session's open requests, and a decided one for five minutes after its decision", () => {
    const decidedAt = (ms: number) => new Date(NOW - ms).toISOString();
    const all = [
      approval({ request: "ap_1" }),
      approval({ request: "ap_2", session: "Other" }),
      approval({ decided: decidedAt(SETTLED_SHOWN_MS - 1_000), request: "ap_3", state: "denied" }),
      approval({
        decided: decidedAt(SETTLED_SHOWN_MS + 1_000),
        request: "ap_4",
        state: "approved",
      }),
      approval({ decided: decidedAt(10_000), request: "ap_5", state: "approving" }),
    ];
    expect(approvalCards(all, "Wren", NOW).map((c) => c.request)).toEqual(["ap_1", "ap_3", "ap_5"]);
  });
});

describe("useNodeApprovalCards", () => {
  let calls: Call[] = [];
  let refuse = false;
  let state: NodeApproval["state"] = "pending";

  beforeEach(() => {
    setPlatform(testPlatform());
    refuse = false;
    state = "pending";
    calls = serve({
      "GET /api/node-approvals": () => ({
        approvals: [
          approval({ decided: state === "pending" ? null : new Date().toISOString(), state }),
        ],
      }),
      "POST /api/node-approvals/:node/:request": ({ body }) => {
        if (refuse) {
          return Response.json(
            { error: "node_unavailable: node nd_7f3a: not connected" },
            { status: 503 },
          );
        }
        const approving =
          typeof body === "object" &&
          body !== null &&
          "decision" in body &&
          body.decision === "approve";
        state = approving ? "approved" : "denied";
        return approval({ decided: new Date().toISOString(), state });
      },
    });
  });

  function mounted() {
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    const wrapper = ({ children }: { readonly children: ReactNode }) =>
      createElement(QueryClientProvider, { client }, children);
    return renderHook(() => useNodeApprovalCards("Wren"), { wrapper });
  }

  it("approves with the digest of the command the card shows, then reads the requests again", async () => {
    const hook = mounted();
    await waitFor(() => expect(hook.result.current.cards).toHaveLength(1));
    const card = hook.result.current.cards[0];
    if (card === undefined) {
      throw new Error("no card");
    }
    await act(() => hook.result.current.approve(card));
    const post = calls.find((c) => c.method === "POST");
    expect(post?.path).toBe("/api/node-approvals/nd_7f3a/ap_1");
    expect(post?.body).toEqual({ command_sha256: DIGEST, decision: "approve" });
    await waitFor(() => expect(hook.result.current.cards[0]?.state).toBe("approved"));
    expect(hook.result.current.failure).toBeNull();
    expect(hook.result.current.deciding).toBeNull();
  });

  it("denies with no digest, and says on the card why an answer did not land", async () => {
    const hook = mounted();
    await waitFor(() => expect(hook.result.current.cards).toHaveLength(1));
    const card = hook.result.current.cards[0];
    if (card === undefined) {
      throw new Error("no card");
    }
    refuse = true;
    await act(() => hook.result.current.deny(card));
    expect(calls.find((c) => c.method === "POST")?.body).toEqual({ decision: "deny" });
    expect(hook.result.current.failure).toEqual({
      key: "nd_7f3a/ap_1",
      message: "node_unavailable: node nd_7f3a: not connected",
    });
    expect(hook.result.current.cards[0]?.open).toBe(true);
  });
});
