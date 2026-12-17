import type { WaitingOn } from "@overlord/api/client/types.gen";
import { unsaid } from "@overlord/api/testing/said";
import { describe, expect, it } from "vitest";
import { waitingLine } from "./waiting";

const base: WaitingOn = {
  detail: "d",
  kind: "question",
  said: unsaid("Waiting on you", "d"),
  text: "Waiting on you",
};

describe("waitingLine", () => {
  it("is the fact's words when it quotes no note", () => {
    expect(
      waitingLine({
        ...base,
        kind: "wait",
        said: unsaid("Waiting on #7 to merge", "d"),
        text: "Waiting on #7 to merge",
      }),
    ).toBe("Waiting on #7 to merge");
  });

  it("appends the note's title alone, never its body", () => {
    expect(
      waitingLine({
        ...base,
        note: "Pick the library",
        note_body: "**Candidates**\n- `bullmq`\n- ✅ `pg-boss`",
      }),
    ).toBe("Waiting on you · Pick the library");
  });

  it("ignores a note with no words", () => {
    expect(waitingLine({ ...base, note: "" })).toBe("Waiting on you");
  });
});
