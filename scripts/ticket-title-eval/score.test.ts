import { describe, expect, it } from "bun:test";
import { cleanTitle, report, runEval, systemText } from "./run.ts";
import { type Case, judgeTitle, scoreTitles } from "./score.ts";
import { COLUMN_CHARS, titleLines } from "./wrap.ts";

const BAD = [
  "Let Overlord set its own secret settings through the config tool, behind per-change authorization and a 15-minute cooldown",
  'Add a "Tight" option to Settings > Reading > Spacing (Normal / Relaxed / Tight)',
  "Study omp's memory backends (off, local, hindsight, mnemopi) and recommend one for Overlord",
];
const GOOD = [
  "Self-set secrets via config tool",
  "Tight reading spacing",
  "Compare omp memory backends",
];

describe("titleLines", () => {
  it("the three screenshot titles take 3 lines or more, their short equivalents 1", () => {
    expect(BAD.map((t) => titleLines(t))).toEqual([4, 3, 3]);
    expect(GOOD.map((t) => titleLines(t))).toEqual([1, 1, 1]);
  });

  it("a word longer than a line is broken, an empty title is one line", () => {
    expect(titleLines("x".repeat(COLUMN_CHARS * 2 + 1))).toBe(3);
    expect(titleLines("")).toBe(1);
  });

  it("keeps two words whose combined width exactly fills the column on one line", () => {
    expect(titleLines(`${"a".repeat(20)} ${"b".repeat(19)}`)).toBe(1);
  });

  it("wraps an unbroken word of exactly two column widths onto two lines", () => {
    expect(titleLines("a".repeat(2 * COLUMN_CHARS))).toBe(2);
  });
});

const CASES: Case[] = [
  { request: "r1", must: [["secret"], ["config"]] },
  { request: "r2", must: [["tight"]] },
  { request: "r3", must: [["memory"], ["backend"]] },
];
const SIXTY_CHARS = `${"a".repeat(39)} ${"b".repeat(20)}`;

describe("scoreTitles", () => {
  it("short titles carrying the key terms pass at 100", () => {
    expect(scoreTitles(GOOD, CASES)).toMatchObject({ passed: true, score: 100, hardBreaches: 0 });
  });

  it("the screenshot titles fail on length, parentheses, rationale and menu path", () => {
    const s = scoreTitles(BAD, CASES);
    expect(s.passed).toBe(false);
    expect(s.verdicts.flatMap((v) => v.hard).join("|")).toMatch(
      /refused.*parentheses|menu path|rationale/u,
    );
  });

  it("a short but wrong or empty-of-meaning title fails", () => {
    const s = scoreTitles(["Config tweaks", "Spacing option", "Memory stuff"], CASES);
    expect(s.verdicts.map((v) => v.hard.length > 0)).toEqual([true, true, true]);
    expect(s.verdicts[0]?.hard).toContain("missing secret");
  });

  it("filler, slug, PR number and a trailing full stop are banned", () => {
    const c: Case = { request: "r", must: [] };
    for (const t of [
      "fix-panel-scroll-ios",
      "Tidy things",
      "Fix tests, PR #12",
      "Tight spacing.",
    ]) {
      expect(judgeTitle(t, c).hard.length).toBeGreaterThan(0);
    }
    expect(judgeTitle("Tight reading spacing", c).hard).toEqual([]);
  });

  it("41 to 60 characters is a soft overshoot, allowed four times, a fifth fails", () => {
    const c: Case = { request: "r", must: [] };
    const soft = "Compare the memory backends of the omp agent now";
    expect(judgeTitle(soft, c)).toMatchObject({ soft: true, hard: [] });
    const four = Array(4).fill(soft) as string[];
    expect(scoreTitles(four, Array(4).fill(c) as Case[]).passed).toBe(true);
    expect(scoreTitles([...four, soft], Array(5).fill(c) as Case[]).passed).toBe(false);
  });

  it("over 60 characters is refused", () => {
    expect(judgeTitle("x ".repeat(31), { request: "r", must: [] }).hard.join()).toContain(
      "refused",
    );
  });

  it("no titles, or a title count that differs from the cases, is an error", () => {
    expect(() => scoreTitles([], [])).toThrow("one title per case");
    expect(() => scoreTitles(["a"], CASES)).toThrow("one title per case");
  });
});

describe("title length and report boundaries", () => {
  it.each([
    ["40 characters are not an overshoot", "x".repeat(40), { hard: [], soft: false }],
    ["60 characters are an overshoot, not a refusal", SIXTY_CHARS, { hard: [], soft: true }],
  ] as const)("%s", (_description, title, expected) => {
    expect(judgeTitle(title, { request: "Fictional request", must: [] })).toMatchObject(expected);
  });

  it("reports the average and clean rate for mixed one- and two-line titles", () => {
    const titles = ["Fictional stamp", `${SIXTY_CHARS}!`];
    const cases: Case[] = [
      { request: "Fictional stamp request", must: [] },
      { request: "Fictional long title request", must: [] },
    ];
    const output = report({ cases, titles, scored: scoreTitles(titles, cases) });
    expect(output).toContain("average 1.50 lines");
    expect(output).toContain("clean 50.0/100: FAIL");
  });
});

describe("runEval", () => {
  it("asks once per case with the help as system text, keeps order, cleans the answers", async () => {
    const seen: string[] = [];
    const run = await runEval(
      "HELP TEXT",
      [
        { request: "a", must: [["title a"]] },
        { request: "b", must: [] },
        { request: "c", must: [] },
      ],
      (system, request) => {
        seen.push(system);
        return Promise.resolve(`\n"Title ${request}"\nextra`);
      },
      2,
    );
    expect(run.titles).toEqual(["Title a", "Title b", "Title c"]);
    expect(seen.every((s) => s.endsWith("`title` parameter: HELP TEXT"))).toBe(true);
    expect(report(run)).toContain("clean 100.0/100: PASS");
  });

  it("cleanTitle strips quotes and backticks and takes the first line", () => {
    expect(cleanTitle("`Fix it`\nbecause")).toBe("Fix it");
    expect(systemText("  x \n")).toContain("parameter: x");
  });
});
