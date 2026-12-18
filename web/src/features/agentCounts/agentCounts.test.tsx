import type { AgentCounts as Counts } from "@overlord/api/client/types.gen";
import { invalidateTopics } from "@overlord/api/shell/changes";
import { serve } from "@overlord/api/testing/fakeOverlordd";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { TooltipProvider } from "@/components/atoms/Tooltip";
import { AgentCounts } from "./AgentCounts";

const PROJECT = "/test/workspace";

describe("the agent counts cell", () => {
  let answer: Counts;
  beforeEach(() => {
    answer = { agents: 2, sessions: 3, subagents: 4 };
    serve({ "GET /api/agent-counts": () => answer });
  });
  afterEach(cleanup);

  function renderCell(variant: "strip" | "sheet" = "strip"): QueryClient {
    const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    render(
      <QueryClientProvider client={queryClient}>
        <TooltipProvider>
          <AgentCounts project={PROJECT} variant={variant} />
        </TooltipProvider>
      </QueryClientProvider>,
    );
    return queryClient;
  }

  it("names each count and spells out what it holds in its tooltip", async () => {
    const user = userEvent.setup();
    renderCell();
    const cell = await screen.findByRole("button", {
      name: "3 sessions · 2 agents · 4 subagents",
    });
    await user.hover(cell);
    expect(
      await screen.findByText(
        "3 sessions in every workspace: main, workers, reviewers, orchestrators",
      ),
    ).toBeTruthy();
    expect(screen.getByText("2 agents running: one omp per live session")).toBeTruthy();
    expect(screen.getByText("4 subagents running: the task children of those agents")).toBeTruthy();
  });

  it("follows the change stream's agent-counts topic", async () => {
    const queryClient = renderCell();
    await screen.findByRole("button", { name: "3 sessions · 2 agents · 4 subagents" });
    answer = { agents: 3, sessions: 3, subagents: null };
    await invalidateTopics(queryClient, PROJECT, ["agent-counts"]);
    expect(
      await screen.findByRole("button", { name: "3 sessions · 3 agents · ? subagents" }),
    ).toBeTruthy();
  });

  it("words the whole line at the foot of a phone's sheet", async () => {
    renderCell("sheet");
    expect(await screen.findByText("3 sessions · 2 agents · 4 subagents")).toBeTruthy();
  });
});
