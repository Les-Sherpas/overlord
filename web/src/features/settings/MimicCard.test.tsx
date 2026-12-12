import type { MimicState } from "@overlord/api/client/types.gen";
import { serve } from "@overlord/api/testing/fakeOverlordd";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { MimicCard } from "./MimicCard";

const PROJECT = "/test/workspace";

function state(over: Partial<MimicState>): MimicState {
  return {
    checkedAt: Date.now() - 5 * 60_000,
    models: ["opus", "sonnet"],
    status: "running",
    url: "http://127.0.0.1:7777",
    ...over,
  };
}

function draw(answer: () => MimicState | Response) {
  serve({ "GET /api/mimic": answer });
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  render(
    <QueryClientProvider client={client}>
      <MimicCard project={PROJECT} />
    </QueryClientProvider>,
  );
}

describe("the Mimic card", () => {
  it("says it is asking until Mimic's state is read", () => {
    draw(() => state({}));
    expect(screen.getByText("Asking Mimic…")).toBeTruthy();
  });

  it("shows a running Mimic: its address, its models, when it was checked, and nothing to fix", async () => {
    draw(() => state({}));
    const card = await screen.findByRole("region", { name: "Mimic" });
    expect(card.textContent).toContain("Running");
    expect(card.textContent).toContain("http://127.0.0.1:7777");
    expect(card.textContent).toContain("Checked 5m ago");
    expect(card.textContent).toContain("Models");
    expect(screen.getByText("opus")).toBeTruthy();
    expect(screen.getByText("sonnet")).toBeTruthy();
    expect(screen.getByRole("status").textContent).toContain("Every model call of overlord");
    expect(screen.queryByText(/^Start Mimic/u)).toBeNull();
  });

  it("says what to do when Mimic does not answer, with the reason it gave", async () => {
    draw(() => state({ detail: "connection refused", models: [], status: "unreachable" }));
    expect(await screen.findByText("Not answering")).toBeTruthy();
    expect(screen.getByText("connection refused")).toBeTruthy();
    expect(screen.getByText(/^Start Mimic, or fix its address or key above/u)).toBeTruthy();
  });

  it("says what to do when overlord does not know where Mimic is, and shows no address", async () => {
    const { url: _url, ...unset } = state({ models: [], status: "not-configured" });
    draw(() => unset);
    expect(await screen.findByText("Not set up")).toBeTruthy();
    expect(screen.getByText("Set Mimic's address and key above.")).toBeTruthy();
    expect(screen.queryByText("http://127.0.0.1:7777")).toBeNull();
  });

  it("lists the flags Mimic reports, and only those", async () => {
    draw(() => state({ fallbackReady: false, poolLocked: true, restoring: false }));
    expect(await screen.findByText("Account pool locked")).toBeTruthy();
    expect(screen.getByText("No fallback account ready")).toBeTruthy();
    expect(screen.queryByText("Restoring its accounts")).toBeNull();
  });

  it("says why the state could not be read when overlordd refuses it", async () => {
    draw(() => Response.json({ error: "mimic is down" }, { status: 502 }));
    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toBe("Mimic not readMimic's state could not be read: mimic is down");
  });
});
