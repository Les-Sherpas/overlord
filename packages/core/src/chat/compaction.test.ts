import { parseFrame } from "@overlord/api/events";
import { describe, expect, it } from "vitest";
import {
  assumedRunning,
  foldCompaction,
  liveEntry,
  methodLabel,
  methodOfAction,
  reasonLabel,
} from "./compaction";

/** One `agent` SSE frame parsed as the chat's boundary does: the event, or null when it is dropped. */
function parsed(event: unknown): { type: string } | null {
  const frame = parseFrame("agent", "42.1", JSON.stringify(event));
  if (!frame.ok) {
    throw new Error(`refused: ${frame.error}`);
  }
  if (frame.frame.event !== "agent") {
    throw new Error("not an agent frame");
  }
  return frame.frame.data;
}

describe("the web's compaction event shapes", () => {
  it("parses the four compaction events exactly as omp writes them (docs/rpc.md)", () => {
    expect(
      parsed({ type: "auto_compaction_start", reason: "threshold", action: "context-full" }),
    ).toEqual({ type: "auto_compaction_start", reason: "threshold", action: "context-full" });
    expect(
      parsed({
        type: "auto_compaction_end",
        action: "remote",
        aborted: false,
        willRetry: true,
        skipped: false,
      }),
    ).toMatchObject({ type: "auto_compaction_end", willRetry: true });
    expect(parsed({ type: "manual_compaction_start", mode: "handoff" })).toEqual({
      type: "manual_compaction_start",
      mode: "handoff",
    });
    expect(
      parsed({
        type: "manual_compaction_end",
        aborted: false,
        result: {
          summary: "…",
          firstKeptEntryId: "e9",
          tokensBefore: 48210,
          details: {},
        },
      }),
    ).toMatchObject({
      type: "manual_compaction_end",
      result: { tokensBefore: 48210 },
    });
  });

  it("keeps the fields omp adds beside the named ones (loose objects)", () => {
    const end = parsed({
      type: "auto_compaction_end",
      action: "shake",
      aborted: false,
      willRetry: false,
      errorMessage: "boom",
      future: 1,
    });
    expect(end).toMatchObject({ errorMessage: "boom", future: 1 });
  });

  it("drops an agent event it does not know, as any other", () => {
    expect(parsed({ type: "some_future_event" })).toBeNull();
  });

  it("refuses a compaction frame whose required field is missing", () => {
    const frame = parseFrame(
      "agent",
      "42.2",
      JSON.stringify({ type: "auto_compaction_start", reason: "threshold" }),
    );
    expect(frame.ok).toBe(false);
  });
});

it("does not turn a skipped pass's observed end into an unobserved start", () => {
  const at = 1_700_000_000_000;
  const pass = foldCompaction(
    [],
    { type: "manual_compaction_end", aborted: false, skipped: true },
    at,
    () => 1,
  )?.[0];
  expect(pass?.endedAt).toBe(at);
  expect(pass?.startedAt).toBeNull();
  expect(pass && liveEntry(pass)).toMatchObject({
    at: null,
    ts: null,
    compaction: { outcome: "skipped" },
  });
});

describe("compaction terms", () => {
  it("names the legacy context-full action soft, as the session line does", () => {
    expect(methodOfAction("context-full")).toBe("soft");
    expect(methodOfAction("snapcompact")).toBe("snapcompact");
    expect(methodOfAction(null)).toBeNull();
  });

  it("says why a pass ran in the user's terms, passing an unknown reason through", () => {
    expect(reasonLabel("threshold")).toBe("context nearly full");
    expect(reasonLabel("overflow")).toBe("context overflowed");
    expect(reasonLabel("manual")).toBe("asked for");
    expect(reasonLabel("weird")).toBe("weird");
    expect(reasonLabel(null)).toBeNull();
  });

  it("names every method the agent ships", () => {
    expect(methodLabel("soft")).toBe("Summarised");
    expect(methodLabel("remote")).toBe("Compacted by the provider");
    expect(methodLabel("snapcompact")).toBe("Snap-compacted");
    expect(methodLabel("handoff")).toBe("Handed off");
    expect(methodLabel("shake")).toBe("Shaken");
    expect(methodLabel(null)).toBe("Compacted");
  });

  it("stands a running pass in for a page that joined mid-pass, with no method and no start", () => {
    expect(assumedRunning("compaction:assumed")).toMatchObject({
      method: null,
      outcome: "running",
      reason: null,
      startedAt: null,
    });
  });
});
