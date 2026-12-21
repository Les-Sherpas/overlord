import { titleLines } from "./wrap.ts";

/** The title help's own limits: a few words, at most 40 characters (the call is refused above 60), 2 lines in the Task column, never 3. */
export const SOFT_CHARS = 40;
export const REFUSED_CHARS = 60;
export const MAX_LINES = 2;
/** Titles allowed over `SOFT_CHARS` (not over `REFUSED_CHARS`) before the eval fails: the help says "at most 40", a model may overshoot now and then. */
export const MAX_SOFT_OVERSHOOTS = 4;

export type Scored = {
  readonly verdicts: readonly Verdict[];
  readonly lines: readonly number[];
  readonly average: number;
  readonly longest: number;
  readonly softOvershoots: number;
  readonly hardBreaches: number;
  readonly score: number;
  readonly passed: boolean;
  readonly reason: string;
};

export function judgeTitle(title: string, c: Case, width?: number): Verdict {
  const chars = [...title.trim()].length;
  const lines = titleLines(title, width);
  const hard: string[] = [];
  if (chars === 0) {
    hard.push("empty");
  }
  const lines = titles.map((t) => titleLines(t, width));
  const average = lines.reduce((a, n) => a + n, 0) / lines.length;
  const longest = Math.max(...lines);
  const softOvershoots = verdicts.filter((v) => v.soft).length;
  const hardBreaches = verdicts.filter((v) => v.hard.length > 0).length;
  const clean = verdicts.filter((v) => v.hard.length === 0 && !v.soft).length;
  const reasons: string[] = [];
  if (hardBreaches > 0) {
    reasons.push(`${hardBreaches} title(s) break a rule`);
  }
  if (longest >= FORBIDDEN_LINES) {
    reasons.push(`a title takes ${longest} lines, over 3`);
  }
  return {
    verdicts,
    lines,
    average,
    longest,
    softOvershoots,
    hardBreaches,
    score: (100 * clean) / titles.length,
    passed: reasons.length === 0,
    reason: reasons.join("; "),
  };
}
