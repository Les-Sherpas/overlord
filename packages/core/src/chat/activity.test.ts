import type { TranscriptEntry } from "@overlord/api/events";
import { describe, expect, it } from "vitest";
import { runningActivity } from "./activity";
import { type ChatState, drawnRows, fold, initial } from "./fold";

function turn(entries: readonly TranscriptEntry[], busy = true): ChatState {
  return { ...initial(entries), busy, startedAt: 1 };
}

const call = (at: number, text: string): TranscriptEntry => ({
  at,
  call: { id: `c${at}`, name: "bash" },
  id: `t${at}`,
  key: `tool:${at}`,
  role: "tool",
  text,
  ts: null,
});

describe("what the running turn is doing", () => {
  it("names the call in flight, the line the transcript draws for it", () => {
    expect(runningActivity(turn([call(1, "bash: bun test")]))).toBe("bash: bun test");
  });

  it("names a later tool even while a failed compaction remains drawn", () => {
    let chat = fold(
      initial([]),
      { event: "agent", id: "1.1", data: { type: "manual_compaction_start" } },
      1,
    );
    chat = fold(
      chat,
      {
        event: "agent",
        id: "1.2",
        data: { type: "manual_compaction_end", aborted: false, errorMessage: "Timed out" },
      },
      2,
    );
    chat = fold(chat, { event: "agent", id: "1.3", data: { type: "agent_start" } }, 3);
    chat = fold(chat, { event: "entry", id: "4:4:t4", data: call(4, "bash: bun test") }, 4);
    expect(drawnRows(chat)).toContainEqual(
      expect.objectContaining({
        kind: "message",
        entry: expect.objectContaining({
          role: "compaction",
          compaction: expect.objectContaining({ outcome: "failed" }),
        }),
      }),
    );
    expect(runningActivity(chat)).toBe("bash: bun test");
  });

  it("does not revive an earlier call across a committed compaction in the transcript", () => {
    const chat = turn([
      call(1, "bash: bun test"),
      {
        at: 2,
        compaction: { outcome: "done" },
        id: "c2",
        key: null,
        role: "compaction",
        text: "",
        ts: null,
      },
    ]);
    expect(runningActivity(chat)).toBeNull();
  });

  it("stays quiet once the last call returned, on a reply, and when it is not running at all", () => {
    const answered = turn([
      call(1, "bash: bun test"),
      {
        at: 2,
        call: { id: "c1", name: "bash" },
        id: "r2",
        key: "result:2",
        role: "result",
        text: "ok",
        ts: null,
      },
    ]);
    expect(runningActivity(answered)).toBeNull();
    expect(
      runningActivity(
        turn([{ at: 3, id: "a3", key: "assistant:3", role: "assistant", text: "done", ts: null }]),
      ),
    ).toBeNull();
    expect(runningActivity(turn([], false))).toBeNull();
    expect(runningActivity(null)).toBeNull();
  });

  it("says thinking while the agent writes a thought, and nothing before its first row", () => {
    expect(
      runningActivity(
        turn([{ at: 1, id: "k1", key: "thinking:1", role: "thinking", text: "hmm", ts: null }]),
      ),
    ).toBe("thinking");
    expect(runningActivity(turn([]))).toBeNull();
  });
});
