import { progressWords } from "./progress.i18n";

/** The margin of error at confidence 0, in points: a model sure of nothing reads ±50, the whole bar's half. */
const MAX_MARGIN = 50;

export const clamp01 = (n: number) => Math.min(1, Math.max(0, n));

/** The watcher's confidence (0–1) as a margin of error on its progress, in points: `(1 − confidence) × 50`. */
export function marginOf(confidence: number): number {
  return Math.round((1 - clamp01(confidence)) * MAX_MARGIN);
}

/** What the bar says in words, both numbers in it: "80%, ±9 points, confidence 83%". */
export function progressText(progress: number, confidence: number): string {
  const percent = Math.round(clamp01(progress) * 100);
  return progressWords("bar", {
    confidence: Math.round(clamp01(confidence) * 100),
    margin: marginOf(confidence),
    percent,
  });
}

/**
 * What is left of the ticket, in the watcher's own words: its remainder, and the minutes it counted. Empty when the
 * state says neither (a state stored before the fields), so the panel draws nothing rather than a guess.
 */
export function remainderText(remaining: string | undefined, minutes: number | undefined): string {
  const left = remaining?.trim() ?? "";
  if (left === "" && minutes === undefined) {
    return "";
  }
  if (minutes === undefined) {
    return left;
  }
  const about = Math.max(0, Math.round(minutes));
  return left === ""
    ? progressWords("left", { n: about })
    : progressWords("leftWith", { left, n: about });
}
