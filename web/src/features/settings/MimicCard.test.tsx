import type { MimicState } from "@overlord/api/client/types.gen";
import { serve } from "@overlord/api/testing/fakeOverlordd";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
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

  it("connects a first Claude account when Mimic has none: the sign-in tab, the pasted code, then Mimic running", async () => {
    const tab = { close: vi.fn(), location: { href: "" }, opener: {} as object | null };
    vi.stubGlobal(
      "open",
      vi.fn(() => tab),
    );
    let accounts = 0;
    const finished: unknown[] = [];
    serve({
      "GET /api/mimic": () =>
        accounts === 0
          ? state({ detail: "has no Claude account connected", models: [], status: "no-account" })
          : state({}),
      "GET /api/setup/preflight": () => ({ checks: [], mimic: "connected", ok: true }),
      "GET /api/usage/status": () => ({ at: Date.now(), status: null }),
      "POST /api/mimic/accounts/sign-in": () => ({
        url: "https://claude.example/oauth/authorize?state=s1",
      }),
      "POST /api/mimic/accounts/sign-in/finish": ({ body }) => {
        finished.push(body);
        accounts += 1;
        return { at: Date.now(), status: null };
      },
    });
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    render(
      <QueryClientProvider client={client}>
        <MimicCard project={PROJECT} />
      </QueryClientProvider>,
    );
    const connect = await screen.findByRole("group", { name: "Connect your Claude account" });
    expect(screen.queryByText("has no Claude account connected")).toBeNull();
    await userEvent.click(screen.getByRole("button", { name: "Open the sign-in page" }));
    await vi.waitFor(() =>
      expect(tab.location.href).toBe("https://claude.example/oauth/authorize?state=s1"),
    );
    const code = screen.getByLabelText("Code");
    await userEvent.type(code, "abc{Enter}");
    expect(screen.getByRole("alert").textContent).toBe(
      "Paste the whole code, with the part after #.",
    );
    await userEvent.type(code, "#s1");
    await userEvent.click(screen.getByRole("button", { name: "Connect" }));
    expect(await screen.findByText("Running")).toBeTruthy();
    expect(connect.isConnected).toBe(false);
    expect(finished).toEqual([{ code: "abc#s1" }]);
    vi.unstubAllGlobals();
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
