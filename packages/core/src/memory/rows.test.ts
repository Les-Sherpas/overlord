import type { MemoryRow } from "@overlord/api/client/types.gen";
import { describe, expect, it } from "vitest";
import { excerpt, rangeSince, scoreLine } from "./rows";

const row: MemoryRow = {
  deletable: false,
  id: 1,
  lexical: { rank: 1, score: -3.2 },
  rank: 2,
  reference: "x#0",
  rerank: null,
  rrf: 0.03,
  score: 0.0327,
  source: "note",
  subject: null,
  tags: [],
  text: "t",
  ts: 1,
  undeletableReason: "derived",
  vector: { rank: 3, score: 0.81 },
};

describe("rangeSince", () => {
  it("counts back from now in epoch seconds, and any time has no bound", () => {
    expect(rangeSince("week", 1_800_000_000_000)).toBe(1_800_000_000 - 7 * 86_400);
    expect(rangeSince("any", 1_800_000_000_000)).toBeNull();
  });
});

describe("excerpt", () => {
  it("keeps a short text whole and cuts a long one on a word", () => {
    expect(excerpt("short")).toEqual({ cut: false, shown: "short" });
    const long = `${"word ".repeat(100)}end`;
    const cut = excerpt(long, 50);
    expect(cut.cut).toBe(true);
    expect(cut.shown).toBe(`${"word ".repeat(10).trimEnd()}…`);
  });
});

describe("scoreLine", () => {
  it("names each ranking a hit is in, and nothing for a listed row", () => {
    expect(scoreLine(row)).toBe(
      "keyword #1 (bm25 -3.20) · meaning #3 (cosine 0.81) · score 0.0327",
    );
    expect(scoreLine({ ...row, rank: null })).toBeNull();
  });
});
