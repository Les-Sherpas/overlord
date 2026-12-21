import type { SessionStatus } from "@overlord/api/client/types.gen";
import type { TranscriptEntry } from "@overlord/api/events";
import { serve } from "@overlord/api/testing/fakeOverlordd";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, render, within } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { CompactionRow } from "./Compaction";

const PROJECT = "/test/workspace";
const SESSION = "Lumpy";

const status = (over: Partial<SessionStatus> = {}): SessionStatus => ({
  asks: [],
  compacting: true,
  context: { percent: 88, tokens: 176_000, window: 200_000 },
  ready: true,
  main: false,
  session_file: "s",
  profile: "worker",
  running: true,
  session: SESSION,
  workspace: PROJECT,
  working: false,
  ...over,
});

function entry(compaction: NonNullable<TranscriptEntry["compaction"]>): TranscriptEntry {
  return {
    at: 1_700_000_000_000,
    compaction,
    id: "e1",
    key: null,
    role: "compaction",
    text: "",
    ts: "2026-11-27T09:00:00.000Z",
  };
}

function show(compaction: NonNullable<TranscriptEntry["compaction"]>, answer = status()) {
  serve({ "GET /api/sessions/:id/status": () => answer });
  const { container } = render(
    <QueryClientProvider
      client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}
    >
      <CompactionRow entry={entry(compaction)} project={PROJECT} session={SESSION} />
    </QueryClientProvider>,
  );
  return container;
}

afterEach(cleanup);

describe("CompactionRow", () => {
  it("names the method, the tokens and the reason of a committed pass", () => {
    const row = show({
      method: "snapcompact",
      outcome: "done",
      reason: "threshold",
      tokens_before: 48_210,
      tokens_after: 12_300,
    });
    const text = row.textContent ?? "";
    expect(text).toContain("Snap-compacted");
    expect(text).toContain("context nearly full");
    expect(text).toContain("48,210 → 12,300 tokens");
    // A committed pass shows the done state, never a status word.
    expect(text).not.toContain("running");
  });

  it("never leaves a skipped, aborted or failed pass silent", () => {
    expect(show({ method: "soft", outcome: "skipped", reason: "idle" }).textContent).toContain(
      "skipped",
    );
    cleanup();
    expect(
      show({ method: "handoff", outcome: "aborted", reason: "overflow" }).textContent,
    ).toContain("cancelled");
    cleanup();
    const failed = show({
      error: "Handoff timed out after 30s",
      method: "handoff",
      outcome: "failed",
    });
    expect(failed.textContent).toContain("failed");
    // A failed pass opens by itself, so its error is in the page.
    expect(within(failed).getByText(/Handoff timed out after 30s/u)).toBeTruthy();
  });

  it("shows a running pass with the context share, never a percentage of the pass", async () => {
    const running = show({ reason: "threshold" });
    expect(running.textContent).toContain("Compacting the conversation");
    expect(await within(running).findByText(/context 88% used/u)).toBeTruthy();
    // The elapsed time counts from the entry's own time (1700000000000, long past: a whole number of seconds).
    expect(running.textContent).toMatch(/\d+s/u);
    // A running pass committed nothing: it never reads as compacted, and has no body to claim it.
    expect(running.textContent).not.toContain("Compacted");
  });

  it("shows a running pass with no context reading as a plain running state", () => {
    const running = show({}, status({ context: null }));
    expect(running.textContent).toContain("running");
  });
});
