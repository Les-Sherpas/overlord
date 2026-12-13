import type { PartV1, RevisionV1 } from "@overlord/api/client/types.gen";
import { PART_TEXTS, WORKER_REVISIONS } from "@overlord/api/testing/roles";
import { describe, expect, it } from "vitest";
import {
  byText,
  changeOf,
  docOfPart,
  foldDiff,
  lineDiff,
  partHistory,
  partText,
  restoreRuleWords,
  restoreWords,
  ruleHistory,
  rulesWithHistory,
  ruleText,
} from "./history";

const revisions = WORKER_REVISIONS.revisions;
const worker = PART_TEXTS.worker as PartV1;

const at = (rev: number): RevisionV1 => revisions.find((r) => r.rev === rev) as RevisionV1;

describe("lineDiff", () => {
  it("keeps the lines both texts share and marks the rest removed or added, in order", () => {
    expect(lineDiff("a\nb\nc\nd", "a\nB\nc\nd\ne")).toEqual([
      { kind: "same", text: "a" },
      { kind: "removed", text: "b" },
      { kind: "added", text: "B" },
      { kind: "same", text: "c" },
      { kind: "same", text: "d" },
      { kind: "added", text: "e" },
    ]);
  });

  it("reads an empty text as no lines, so a rule written or deleted is all added or all removed", () => {
    expect(lineDiff("", "one\ntwo")).toEqual([
      { kind: "added", text: "one" },
      { kind: "added", text: "two" },
    ]);
    expect(lineDiff("one", "")).toEqual([{ kind: "removed", text: "one" }]);
    expect(lineDiff("", "")).toEqual([]);
  });

  it("finds the longest run of shared lines inside a changed middle", () => {
    const lines = lineDiff("x\n1\n2\n3\ny", "x\n0\n1\n2\n3\n4\ny");
    expect(lines.filter((l) => l.kind === "same").map((l) => l.text)).toEqual([
      "x",
      "1",
      "2",
      "3",
      "y",
    ]);
    expect(lines.filter((l) => l.kind === "added").map((l) => l.text)).toEqual(["0", "4"]);
  });
});

describe("foldDiff", () => {
  it("folds kept lines away from every change into a counted gap", () => {
    const before = Array.from({ length: 20 }, (_, i) => `line ${i}`).join("\n");
    const after = before.replace("line 10", "line ten");
    const rows = foldDiff(lineDiff(before, after), 2);
    expect(rows[0]).toEqual({ count: 8, kind: "gap" });
    expect(rows.slice(1, 7).map((r) => (r.kind === "gap" ? "gap" : r.text))).toEqual([
      "line 8",
      "line 9",
      "line 10",
      "line ten",
      "line 11",
      "line 12",
    ]);
    expect(rows[7]).toEqual({ count: 7, kind: "gap" });
  });
});

describe("a part's text and a rule's, as history compares them", () => {
  it("writes each rule in its block with its examples and whether it is off", () => {
    const text = partText(docOfPart(worker));
    expect(text).toContain(
      '<rule id="follow-ups">\nA follow-up is a new task, asked from the main session.\n(switched off)\n</rule>',
    );
    expect(text).toContain(
      '<example kind="pass">The spec leaves the retry count open: pick 3 and note why.</example>',
    );
    expect(text.endsWith("A task reaches you as a prompt: start it.")).toBe(true);
  });

  it("reads a prose part as its text alone, and a rule the part does not hold as nothing", () => {
    expect(partText({ body: " Be brief. \n", footer: null, header: null, rules: [] })).toBe(
      "Be brief.",
    );
    expect(ruleText(undefined)).toBe("");
  });

  it("writes where a moved rule is read, so a save that only moved it differs from now", () => {
    const rule = worker.rules.find((r) => r.id === "ticket") as PartV1["rules"][number];
    const moved = { ...rule, place: { at: "after" as const, rule: "ask" } };
    expect(ruleText(rule)).not.toContain("(read");
    expect(ruleText({ ...rule, place: { at: "first" } }).endsWith("\n(read first)")).toBe(true);
    expect(lineDiff(ruleText(moved), ruleText(rule)).filter((l) => l.kind !== "same")).toEqual([
      { kind: "removed", text: "(read right after rule ask)" },
    ]);
    const save = {
      ...at(3),
      rev: 4,
      rules: at(3).rules.map((r) => (r.id === "ticket" ? moved : r)),
    };
    expect(ruleHistory([at(3), save], "ticket")[0]).toMatchObject({
      change: "edited",
      newest: true,
    });
    expect(ruleHistory([at(3), save], "ticket")[0]?.revision.rev).toBe(4);
  });

  it("reads the newest save as the part now: no line differs", () => {
    const now = partText(docOfPart(worker));
    expect(lineDiff(partText(at(3)), now).every((l) => l.kind === "same")).toBe(true);
    expect(lineDiff(partText(at(1)), now).filter((l) => l.kind !== "same")).toEqual([
      { kind: "removed", text: "Do your task fully." },
      { kind: "added", text: "Do your task fully, and keep its notes current." },
      { kind: "added", text: "(switched off)" },
    ]);
  });
});

describe("partHistory", () => {
  it("lists the saves newest first, each with what it changed, the newest marked as now", () => {
    expect(
      partHistory(revisions).map((e) => [e.revision.rev, e.change, e.newest] as const),
    ).toEqual([
      [3, "ticket edited · follow-ups switched off", true],
      [2, "ticket edited", false],
      [1, "first save", false],
    ]);
  });

  it("names a block edited, a rule added or deleted, and a save that changed no text", () => {
    const before = { ...at(3), header: "Old.", rules: at(3).rules.filter((r) => r.id !== "ask") };
    const after = { ...at(3), rules: at(3).rules.filter((r) => r.id !== "red-ci") };
    expect(changeOf(before, after)).toBe("Header edited · ask added · red-ci deleted");
    expect(changeOf(at(3), at(3))).toBe("no change to the text");
  });
});

describe("ruleHistory", () => {
  it("lists only the saves that changed the rule, the newest of them as the rule now", () => {
    expect(
      ruleHistory(revisions, "ticket").map((e) => [e.revision.rev, e.change, e.newest] as const),
    ).toEqual([
      [3, "edited", true],
      [2, "edited", false],
    ]);
    expect(
      ruleHistory(revisions, "follow-ups").map((e) => [e.revision.rev, e.change] as const),
    ).toEqual([[3, "switched off"]]);
  });

  it("counts the first save for a rule of the workspace's own, and none for a rule no save touched", () => {
    expect(ruleHistory(revisions, "red-ci").map((e) => [e.revision.rev, e.change])).toEqual([
      [1, "added"],
    ]);
    expect(ruleHistory(revisions, "ask")).toEqual([]);
    expect([...rulesWithHistory(revisions)].sort()).toEqual(["follow-ups", "red-ci", "ticket"]);
  });

  it("says a rule taken back to its shipped text, a deletion and a later addition", () => {
    const ticketShipped = at(1).rules;
    const without = at(3).rules.filter((r) => r.id !== "red-ci");
    const saves: RevisionV1[] = [
      at(2),
      { ...at(3), rev: 4, rules: ticketShipped },
      { ...at(3), rev: 5, rules: without },
      { ...at(3), rev: 6 },
    ];
    expect(ruleHistory(saves, "ticket").map((e) => [e.revision.rev, e.change])).toEqual([
      [5, "edited"],
      [4, "back to shipped"],
      [2, "edited"],
    ]);
    expect(ruleHistory(saves, "red-ci").map((e) => [e.revision.rev, e.change])).toEqual([
      [6, "added"],
      [5, "deleted"],
      [2, "added"],
    ]);
  });
});

describe("words", () => {
  it("says who saved and names a restore after who it reaches", () => {
    expect(byText("user")).toBe("you");
    expect(byText("migration")).toBe("the migration");
    expect(byText("a-script")).toBe("a-script");
    expect(restoreWords("Worker", 2, 1)).toEqual({
      button: "Restore for 1 role",
      title: "Restore “Worker” to revision 2?",
    });
    expect(restoreRuleWords("ask", "Merge procedure", 4, 4).button).toBe("Restore for 4 roles");
  });
});
