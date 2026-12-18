import type { SessionStatus } from "@overlord/api/client/types.gen";
import { type Call, notFound, serve } from "@overlord/api/testing/fakeOverlordd";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it } from "vitest";
import { ContextGauge } from "./ContextGauge";
import { ContextMeter } from "./ContextMeter";

const PROJECT = "/test/workspace";

const status = (over: Partial<SessionStatus>): SessionStatus => ({
  asks: [],
  compacting: false,
  context: { percent: 72.4, tokens: 144_800, window: 200_000 },
  ready: true,
  main: false,
  session_file: "s",
  profile: "worker",
  running: true,
  session: "Lumpy",
  workspace: PROJECT,
  working: false,
  ...over,
});

let calls: Call[] = [];

function show(answer: SessionStatus | null) {
  calls = serve({
    "GET /api/sessions/:id/status": (received) => answer ?? notFound(received),
    "POST /api/sessions/:id/compact": () => ({}),
  });
  render(
    <QueryClientProvider
      client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}
    >
      <ContextMeter session="Lumpy" project={PROJECT} />
    </QueryClientProvider>,
  );
}

afterEach(cleanup);

describe("ContextMeter", () => {
  it("names the share, its tone and the session", async () => {
    show(status({}));
    const meter = await screen.findByRole("status");
    expect(meter.textContent).toContain("Context 72% used, Lumpy");
    expect(meter.dataset.tone).toBe("warn");
  });

  it("draws nothing when the usage is unknown or the session is not running", async () => {
    show(status({ context: null }));
    await waitFor(() => expect(calls.length).toBeGreaterThan(0));
    expect(screen.queryByRole("status")).toBeNull();
    cleanup();
    show(status({ running: false }));
    await waitFor(() => expect(calls.length).toBeGreaterThan(0));
    expect(screen.queryByRole("status")).toBeNull();
    cleanup();
    show(null);
    await waitFor(() => expect(calls.length).toBeGreaterThan(0));
    expect(screen.queryByRole("status")).toBeNull();
  });

  it("compacts that session after the yes", async () => {
    show(status({}));
    const user = userEvent.setup();
    await user.click(await screen.findByRole("button", { name: /Summarise Lumpy/u }));
    await user.click(await screen.findByRole("button", { name: "Summarise" }));
    await waitFor(() =>
      expect(
        calls.some((c) => c.method === "POST" && c.path === "/api/sessions/Lumpy/compact"),
      ).toBe(true),
    );
  });

  it("disables the button while a turn or a compaction runs", async () => {
    show(status({ working: true }));
    expect(
      (await screen.findByRole("button", { name: /Summarise Lumpy/u })).hasAttribute("disabled"),
    ).toBe(true);
    cleanup();
    show(status({ compacting: true }));
    expect(
      (await screen.findByRole("button", { name: /Summarising… Lumpy/u })).hasAttribute("disabled"),
    ).toBe(true);
  });
});

describe("ContextGauge", () => {
  it("says the share in its tone and the word, and nothing while it is unknown", async () => {
    serve({ "GET /api/sessions/:id/status": () => status({}) });
    const client = () => new QueryClient({ defaultOptions: { queries: { retry: false } } });
    render(
      <QueryClientProvider client={client()}>
        <ContextGauge session="Lumpy" project={PROJECT} />
      </QueryClientProvider>,
    );
    const gauge = await screen.findByRole("status");
    expect(gauge.textContent).toBe("72% context");
    expect(gauge.querySelector("[data-tone]")?.getAttribute("data-tone")).toBe("warn");
    cleanup();
    const reads = serve({ "GET /api/sessions/:id/status": () => status({ context: null }) });
    render(
      <QueryClientProvider client={client()}>
        <ContextGauge session="Lumpy" project={PROJECT} />
      </QueryClientProvider>,
    );
    await waitFor(() => expect(reads.length).toBeGreaterThan(0));
    expect(screen.queryByRole("status")).toBeNull();
  });
});
