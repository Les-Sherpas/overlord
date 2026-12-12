import { describe, expect, it } from "vitest";
import { zCompacted, zNavigated } from "./client/zod.gen";

/** What the generated validators take of overlordd's real answers: the sdk checks every response with them. */
describe("the generated answer schemas", () => {
  it("take a compaction as the agent answers it, its file details included", () => {
    const answer = {
      details: { modifiedFiles: ["src/b.ts"], readFiles: ["src/a.ts"] },
      firstKeptEntryId: "a1b2c3d4",
      shortSummary: "Fixed the parser",
      summary: "## Goal\nFix the parser.\n",
      tokensBefore: 182_400,
    };
    expect(zCompacted.parse(answer)).toEqual(answer);
  });

  it("take an open answer carrying more than it names, whatever the type of the rest", () => {
    const answer = { cancelled: false, editorText: "redo it", note: 3 };
    expect(zNavigated.safeParse(answer).success).toBe(true);
  });
});
