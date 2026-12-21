import { titleLines } from "./wrap.ts";

/** The title help's own limits: a few words, at most 40 characters (the call is refused above 60), 2 lines in the Task column, never 3. */
export const SOFT_CHARS = 40;
export const REFUSED_CHARS = 60;
export const MAX_LINES = 2;
/** Titles allowed over `SOFT_CHARS` (not over `REFUSED_CHARS`) before the eval fails: the help says "at most 40", a model may overshoot now and then. */
export const MAX_SOFT_OVERSHOOTS = 4;

/** A case: the request the model titles, and `must`, groups of alternative regex sources of which every group must match the title (case-insensitive). */
export type Case = {
  readonly request: string;
  readonly must: readonly (readonly string[])[];
};

/** Rules of the help a title breaks no matter its length. Each is hard: one breach fails the eval. */
const BANS: readonly (readonly [string, RegExp])[] = [
  ["parentheses or list", /[()[\]]|,.*,|\s\/\s/u],
  ["menu path", />|\u2192|\u203a/u],
  ["rationale", /\b(so that|behind|through|because|in order to|since|otherwise)\b/iu],
  ["slug", /^\S*[-_]\S*$|\b[a-z0-9]+(-[a-z0-9]+){4,}\b/u],
  ["PR number", /#\d+|\bPRs?\b|\bpull request\b/iu],
  [
    "sentence or filler",
    /[.!?]\s*$|\b(various|misc|stuff|things?|etc|several|improvements?|tweaks?)\b/iu,
  ],
];

export type Verdict = {
  readonly title: string;
  readonly chars: number;
  readonly lines: number;
  /** Hard breaches: refused length, 3+ lines, a banned form, a missing key term. */
  readonly hard: readonly string[];
  /** Over 40 characters but not refused. */
  readonly soft: boolean;
};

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
  if (chars > REFUSED_CHARS) {
    hard.push(`${chars} chars, refused above ${REFUSED_CHARS}`);
  }
  if (lines > MAX_LINES) {
    hard.push(`${lines} lines`);
  }
  for (const [name, re] of BANS) {
    if (re.test(title)) {
      hard.push(name);
    }
  }
  for (const group of c.must) {
    if (!group.some((alt) => new RegExp(alt, "iu").test(title))) {
      hard.push(`missing ${group.join("|")}`);
    }
  }
  return { title, chars, lines, hard, soft: chars > SOFT_CHARS && chars <= REFUSED_CHARS };
}

/** Score one title per case. Fails on any hard breach or more than `MAX_SOFT_OVERSHOOTS` titles over 40 characters. */
export function scoreTitles(
  titles: readonly string[],
  cases: readonly Case[],
  width?: number,
): Scored {
  if (titles.length === 0 || titles.length !== cases.length) {
    throw new Error("scoreTitles: need one title per case");
  }
  const verdicts = titles.map((t, i) => judgeTitle(t, cases[i] as Case, width));
  const lines = verdicts.map((v) => v.lines);
  const average = lines.reduce((a, n) => a + n, 0) / lines.length;
  const longest = Math.max(...lines);
  const softOvershoots = verdicts.filter((v) => v.soft).length;
  const hardBreaches = verdicts.filter((v) => v.hard.length > 0).length;
  const clean = verdicts.filter((v) => v.hard.length === 0 && !v.soft).length;
  const reasons: string[] = [];
  if (hardBreaches > 0) {
    reasons.push(`${hardBreaches} title(s) break a rule`);
  }
  if (softOvershoots > MAX_SOFT_OVERSHOOTS) {
    reasons.push(
      `${softOvershoots} titles over ${SOFT_CHARS} chars, allowed ${MAX_SOFT_OVERSHOOTS}`,
    );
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
