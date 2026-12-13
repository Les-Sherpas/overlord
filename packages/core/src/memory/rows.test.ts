import type { MemoryRow } from "@overlord/api/client/types.gen";
import { describe, expect, it } from "vitest";
import {
  countLine,
  excerpt,
  filterWords,
  rangeSince,
  rowSourceLabel,
  scoreDetail,
  scoreLine,
} from "./rows";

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
  it("says in words which rankings a hit is in, and nothing for a listed row", () => {
    expect(scoreLine(row)).toBe("matched words #1 · meaning #3");
    expect(scoreLine({ ...row, lexical: null, vector: null })).toBe("best match #2");
    expect(scoreLine({ ...row, rank: null })).toBeNull();
  });

  it("keeps the numbers for the Why", () => {
    expect(scoreDetail(row)).toBe("bm25 -3.20 · cosine 0.81 · score 0.0327");
    expect(scoreDetail({ ...row, rank: null })).toBeNull();
  });
});

describe("rowSourceLabel", () => {
  it("names a source in the singular, in the workspace's words", () => {
    const vocab = { ticket: { many: "tasks", one: "task" } };
    expect(rowSourceLabel("subject", vocab)).toBe("Task");
    expect(rowSourceLabel("session", vocab)).toBe("Session");
    expect(rowSourceLabel("retain", vocab)).toBe("Retained");
    expect(rowSourceLabel("elsewhere", vocab)).toBe("elsewhere");
  });
});

describe("countLine", () => {
  const page = {
    backend: "local",
    docs: 1284,
    query: "",
    reason: null,
    rerank: null,
    rows: [],
    total: 1284,
    vector: null,
  } as const;
  it("counts the rows loaded of those matching, so a cut list never claims them all", () => {
    expect(countLine(page, 20)).toBe("20 of 1284 rows, newest first");
    expect(countLine({ ...page, total: 40 }, 20)).toBe("20 of 40 matching rows, newest first");
    expect(countLine({ ...page, total: 6 }, 6)).toBe("6 matching rows, newest first");
    expect(countLine({ ...page, docs: 1, total: 1 }, 1)).toBe("1 row, newest first");
  });
  it("counts a search's hits and a skipped stage", () => {
    expect(countLine({ ...page, query: "guard", vector: "skipped: no model" }, 1)).toBe(
      "1 hit for “guard” · meaning search off: no model",
    );
  });
});

describe("filterWords", () => {
  it("names the sources kept in filter order and the time range, and nothing when none narrows", () => {
    expect(filterWords([], "any", {})).toBeNull();
    expect(filterWords(["retain", "pin"], "any", {})).toBe("Pins, Retained");
    expect(filterWords([], "week", {})).toBe("last 7 days");
    expect(filterWords(["note"], "day", {})).toBe("Notes · last 24 hours");
  });
});

describe("countLine with filters", () => {
  const page = {
    backend: "local",
    docs: 9,
    query: "",
    reason: null,
    rerank: "skipped: fewer than two hits to order",
    rows: [],
    total: 2,
    vector: "used",
  } as const;
  it("puts the filters before a stage the search went without", () => {
    expect(countLine(page, 2, "Retained · last 7 days")).toBe(
      "2 matching rows, newest first · Retained · last 7 days · reranking off: fewer than two hits to order",
    );
  });
});
