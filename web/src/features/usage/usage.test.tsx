import type { UsageStatus } from "@overlord/api/client/types.gen";
import { serve } from "@overlord/api/testing/fakeOverlordd";
import { GOLDEN } from "@overlord/core/testing/fixtures/mimic-parts";
import type { Part } from "@overlord/core/usage/mimic-status";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { Usage } from "./Usage";
import { gaugeTone, UsageLine } from "./UsageLine";

const CASES = GOLDEN.cases;
const NOW = GOLDEN.now;

const text = (line: readonly Part[]): string => line.map((part) => part.text).join("·");

describe("the line", () => {
  it.each(CASES)("$name: Mimic's words, in Mimic's order", ({ status, parts: want }) => {
    render(<UsageLine now={NOW} status={status} />);
    expect(screen.getByTestId("usage-line").textContent).toBe(text(want));
  });

  it("draws the state in its tone without a dot: overlordd's cell holds the one health dot", () => {
    const ready = CASES.find((c) => c.name === "approx, realm lockout");
    render(<UsageLine now={NOW} status={ready?.status ?? null} />);
    expect(screen.getByTestId("usage-line").querySelector(".rounded-full.size-2")).toBeNull();
  });

  it("draws the gauge on the share left only: the reset within the hour reads with no gauge", () => {
    const near = CASES.find((c) => c.name === "reset within the hour");
    render(<UsageLine now={NOW} status={near?.status ?? null} />);
    const gauges = screen.getAllByTestId("usage-gauge");
    expect(gauges.map((g) => g.parentElement?.textContent)).toEqual(["66% left"]);
    const reset = screen.getByText("38% in 40m");
    expect(reset.querySelector("[data-testid=usage-gauge]")).toBeNull();
  });
});

const ANSWER: UsageStatus = {
  at: NOW,
  status: {
    proxyRunning: true,
    usage: {
      accounts: [
        {
          fiveHour: { resetsAt: NOW + 3_600_000, usedPct: 25 },
          label: "Work - 20x",
          lastError: null,
          sevenDay: { resetsAt: NOW + 2 * 86_400_000, usedPct: 43 },
          stale: false,
        },
        {
          fiveHour: null,
          label: "Perso - 20x",
          lastError: { at: NOW, retryAt: NOW, status: 429 },
          sevenDay: { resetsAt: null, usedPct: 0 },
          stale: true,
        },
      ],
      lockout: null,
      pace: { short: 0.64, sustainable: 1.05 },
      pool: { approx: false, nextResetAt: NOW + 86_400_000, staleSince: null, usedPct: 34 },
      prediction: null,
      projection: { at: NOW + 86_400_000, state: "ready", usedPctAtReset: 61.7 },
    },
  },
};

describe("the usage cell", () => {
  let answer: UsageStatus = ANSWER;
  let down = false;
  beforeEach(() => {
    vi.useFakeTimers({ now: NOW, shouldAdvanceTime: true });
    serve({
      "GET /api/usage/status": () =>
        down ? Response.json({ error: "overlordd is restarting" }, { status: 503 }) : answer,
    });
  });
  afterEach(() => {
    vi.useRealTimers();
    answer = ANSWER;
    down = false;
  });

  function renderBar(): QueryClient {
    const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    render(
      <QueryClientProvider client={queryClient}>
        <Usage project="/test/workspace" />
      </QueryClientProvider>,
    );
    return queryClient;
  }

  it("keeps the last answer, marked as not updating, while overlordd does not answer", async () => {
    const queryClient = renderBar();
    const bar = await screen.findByRole("button", { name: /Subscription Usage/u });
    expect(bar.textContent).not.toContain("Not updating");
    down = true;
    await queryClient.refetchQueries();
    await waitFor(() => expect(bar.textContent).toContain("Not updating"));
    // Named by what it shows: the stale mark is part of the name speech input and screen readers get.
    expect(screen.getByRole("button", { name: /^Subscription Usage.*Not updating/u })).toBe(bar);
    expect(screen.getByTestId("usage-line").textContent).toMatch(/^mimic·66% left/u);
  });

  it("draws the line from overlordd's answer, and opens one row per account with where the figures come from", async () => {
    renderBar();
    const bar = await screen.findByRole("button", { name: /^Subscription Usage/u });
    // The clock runs on from NOW while the test does: a countdown may read a minute short.
    expect(screen.getByTestId("usage-line").textContent).toMatch(
      /^mimic·66% left·38% in (1d 0h|23h 59m)·0\.6× pace·no lockout$/u,
    );
    await userEvent.click(bar);
    expect(await screen.findByText("Work - 20x")).toBeTruthy();
    expect(screen.getByText(/^5h 75% left, resets in (1h 0m|59m)$/u)).toBeTruthy();
    expect(screen.getByText(/^7d 57% left, resets in (2d 0h|1d 23h)$/u)).toBeTruthy();
    expect(screen.getByText("stale")).toBeTruthy();
    expect(screen.getByText("refresh failing")).toBeTruthy();
    expect(screen.getByText(/Figures from Mimic/u)).toBeTruthy();
    expect(screen.getByRole("slider", { name: /^Week forecast: /u })).toBeTruthy();
    expect(screen.getAllByTestId("usage-forecast-refill")).toHaveLength(1);
  });

  it("draws nothing when Mimic does not answer", async () => {
    answer = { at: NOW, status: null };
    const queryClient = renderBar();
    await waitFor(() =>
      expect(queryClient.getQueryCache().getAll()[0]?.state.status).toBe("success"),
    );
    expect(screen.queryByRole("button", { name: /Subscription Usage/u })).toBeNull();
    expect(screen.queryByText(/usage unavailable/u)).toBeNull();
  });
});

describe("gaugeTone", () => {
  it("stays on the ok token while half the week or less is spent", () => {
    expect(gaugeTone(0)).toEqual({ color: "var(--ok)" });
    expect(gaugeTone(50)).toEqual({ color: "var(--ok)" });
  });

  it("leaves ok gradually, so no step jumps a colour: just past half is still nearly ok", () => {
    expect(gaugeTone(51).color).toBe("color-mix(in oklab, var(--warn) 4%, var(--ok))");
    expect(gaugeTone(75).color).toBe("color-mix(in oklab, var(--warn) 100%, var(--ok))");
    expect(gaugeTone(76).color).toBe("color-mix(in oklab, var(--destructive) 4%, var(--warn))");
    expect(gaugeTone(100).color).toBe("color-mix(in oklab, var(--destructive) 100%, var(--warn))");
  });

  it("clamps what is out of range", () => {
    expect(gaugeTone(-5)).toEqual({ color: "var(--ok)" });
    expect(gaugeTone(140).color).toBe(gaugeTone(100).color);
  });
});
