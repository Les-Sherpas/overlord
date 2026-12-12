import { describe, expect, it } from "bun:test";
import { cleanTitle, report, runEval, systemText } from "./run.ts";
import { scoreTitles } from "./score.ts";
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
});

describe("scoreTitles", () => {
  it("short titles pass at 100", () => {
    const s = scoreTitles(GOOD);
    expect(s).toMatchObject({ passed: true, score: 100, average: 1, longest: 1 });
  });

  it("the screenshot titles fail: an average over 2 and a title of 4 lines", () => {
    const s = scoreTitles(BAD);
    expect(s.passed).toBe(false);
    expect(s.reason).toBe("average 3.33 lines, over 2; a title takes 4 lines, over 3");
    expect(s.score).toBeLessThan(50);
  });

  it("a 3-line title among short ones passes, 4 lines never does", () => {
    expect(scoreTitles([...GOOD, BAD[1] ?? ""]).passed).toBe(true);
    expect(scoreTitles([...GOOD, "x".repeat(COLUMN_CHARS * 3 + 1)]).passed).toBe(false);
  });

  it("no titles is an error, never a pass", () => {
    expect(() => scoreTitles([])).toThrow("no titles");
  });
});

describe("runEval", () => {
  it("asks once per request with the help as system text, keeps order, cleans the answers", async () => {
    const seen: string[] = [];
    const run = await runEval(
      "HELP TEXT",
      ["a", "b", "c"],
      (system, request) => {
        seen.push(system);
        return Promise.resolve(`\n"Title ${request}"\nextra`);
      },
      2,
    );
    expect(run.titles).toEqual(["Title a", "Title b", "Title c"]);
    expect(seen.every((s) => s.endsWith("`title` parameter: HELP TEXT"))).toBe(true);
    expect(report(run)).toContain("average 1.00 lines, longest 1, score 100.0/100: PASS");
  });

  it("cleanTitle strips quotes and backticks and takes the first line", () => {
    expect(cleanTitle("`Fix it`\nbecause")).toBe("Fix it");
    expect(systemText("  x \n")).toContain("parameter: x");
  });
});
