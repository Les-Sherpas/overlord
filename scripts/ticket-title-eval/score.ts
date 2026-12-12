import { titleLines } from "./wrap.ts";

/** Lines a title may take before it is penalised, the average the eval allows, and the line count no title may reach. */
export const FREE_LINES = 2;
export const MAX_AVERAGE_LINES = 2;
export const FORBIDDEN_LINES = 4;
/** Points lost per line beyond `FREE_LINES`, averaged over the titles; 100 is the best score. */
export const PENALTY_PER_EXTRA_LINE = 50;

export type Scored = {
  readonly lines: readonly number[];
  readonly average: number;
  readonly longest: number;
  readonly score: number;
  readonly passed: boolean;
  readonly reason: string;
};

/** Score `titles`: fails above an average of 2 lines or with any title of 4 lines or more (over 3). */
export function scoreTitles(titles: readonly string[], width?: number): Scored {
  if (titles.length === 0) {
    throw new Error("scoreTitles: no titles to score");
  }
  const lines = titles.map((t) => titleLines(t, width));
  const average = lines.reduce((a, n) => a + n, 0) / lines.length;
  const longest = Math.max(...lines);
  const extra = lines.reduce((a, n) => a + Math.max(0, n - FREE_LINES), 0);
  const score = Math.max(0, 100 - (PENALTY_PER_EXTRA_LINE * extra) / titles.length);
  const reasons: string[] = [];
  if (average > MAX_AVERAGE_LINES) {
    reasons.push(`average ${average.toFixed(2)} lines, over ${MAX_AVERAGE_LINES}`);
  }
  if (longest >= FORBIDDEN_LINES) {
    reasons.push(`a title takes ${longest} lines, over 3`);
  }
  return {
    lines,
    average,
    longest,
    score,
    passed: reasons.length === 0,
    reason: reasons.join("; "),
  };
}
