import type { NodeApproval } from "@overlord/api/client/types.gen";
import { serve } from "@overlord/api/testing/fakeOverlordd";
import { cardView } from "@overlord/core/node/approval";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { NodeApprovalCardView, NodeApprovals } from "./NodeApprovalCard";

const INSTALL = '/bin/bash -c "$(curl -fsSL https://brew.example/install.sh)"';
const DIGEST = "3f2a9c41d7e05b6a8c1f4e2d9b7a6c5e4d3c2b1a0f9e8d7c6b5a4f3e2d1c0b9a";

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
    script_sha256: null,
    session: "Wren",
    state: "pending",
    why: "Homebrew is not installed on this laptop",
    ...over,
  };
}

function draw(over: Partial<NodeApproval> = {}, failure: string | null = null) {
  const onApprove = vi.fn();
  const onDeny = vi.fn();
  const { container, unmount } = render(
    <NodeApprovalCardView
      card={cardView(approval(over))}
      deciding={false}
      failure={failure}
      onApprove={onApprove}
      onDeny={onDeny}
    />,
  );
  return { container, onApprove, onDeny, unmount };
}

describe("NodeApprovalCardView", () => {
  it("shows the exact command and its digest, and answers with Approve and run or Deny", async () => {
    const { onApprove, onDeny } = draw();
    expect(screen.getByRole("heading", { name: "Run a command on laptop-demo?" })).toBeDefined();
    expect(screen.getByLabelText("Command").textContent).toBe(INSTALL);
    expect(screen.getByText(DIGEST)).toBeDefined();
    expect(screen.getByText("Homebrew is not installed on this laptop")).toBeDefined();
    await userEvent.click(screen.getByRole("button", { name: "Approve and run" }));
    await userEvent.click(screen.getByRole("button", { name: "Deny" }));
    expect(onApprove).toHaveBeenCalledOnce();
    expect(onDeny).toHaveBeenCalledOnce();
  });

  it("has no field at all, so a password can never be typed into it", () => {
    for (const state of ["pending", "approved", "refused"] as const) {
      const { container, unmount } = draw({ state }, "node_unavailable");
      expect(container.querySelectorAll("input, textarea, select, [contenteditable]")).toHaveLength(
        0,
      );
      unmount();
    }
  });

  it("offers no answer once decided and says what came of it", () => {
    draw({ decided: "2026-12-13T09:00:00Z", state: "refused" });
    expect(screen.queryByRole("button")).toBeNull();
    expect(screen.getByRole("status").textContent).toContain("It did not run on this answer");
  });

  it("marks a script digest as the session's claim, not a checked one", () => {
    draw({ script_sha256: "a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e8f90" });
    expect(screen.getByText("Script SHA-256 (stated, not checked)")).toBeDefined();
  });

  it("offers only Approve once a run was sent that may have run", () => {
    draw({ run_sent: true });
    expect(screen.getByRole("button", { name: "Approve and run" })).toBeDefined();
    expect(screen.queryByRole("button", { name: "Deny" })).toBeNull();
    expect(screen.getByRole("status").textContent).toContain("it may have run");
  });

  it("says on the card why an answer did not land", () => {
    draw({}, "node_unavailable: node nd_7f3a: not connected");
    expect(screen.getByRole("alert").textContent).toContain("not connected");
  });
});

describe("NodeApprovals", () => {
  it("draws the named sessions' requests only, and nothing when they have none", async () => {
    serve({
      "GET /api/node-approvals": () => ({
        approvals: [approval(), approval({ request: "ap_2", session: "Other" })],
      }),
    });
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    const { container, rerender } = render(
      <QueryClientProvider client={client}>
        <NodeApprovals sessions={["Wren"]} />
      </QueryClientProvider>,
    );
    expect(await screen.findAllByRole("heading", { name: /Run a command on/u })).toHaveLength(1);
    rerender(
      <QueryClientProvider client={client}>
        <NodeApprovals sessions={["Nobody"]} />
      </QueryClientProvider>,
    );
    expect(container.innerHTML).toBe("");
  });
});
