import type { MemoryRow } from "@overlord/api/client/types.gen";
import { MEMORY_SOURCES, type MemorySource } from "@overlord/api/memory/query";
import type { Vocab } from "@overlord/api/vocab";
import { word } from "../vocab";

/** The filter's label for each source, in the workspace's words. */
export function sourceLabel(source: MemorySource, vocab: Vocab): string {
  switch (source) {
    case "subject":
      return word(vocab, "ticket", { many: true, sentence: true });
    case "note":
      return "Notes";
    case "pin":
      return "Pins";
    case "retain":
      return "Retained";
    case "session":
      return "Sessions";
  }
}

export const SOURCE_ORDER: readonly MemorySource[] = MEMORY_SOURCES;

/** How far back the time filter reaches. */
export const RANGES = [
  { id: "any", label: "Any time", seconds: null },
  { id: "day", label: "Last 24 hours", seconds: 86_400 },
  { id: "week", label: "Last 7 days", seconds: 7 * 86_400 },
  { id: "month", label: "Last 30 days", seconds: 30 * 86_400 },
] as const;

export type RangeId = (typeof RANGES)[number]["id"];

/** The lower bound (epoch seconds) of `range` counted back from `nowMs`; null for any time. */
export function rangeSince(range: RangeId, nowMs: number): number | null {
  const found = RANGES.find((r) => r.id === range);
  return found === undefined || found.seconds === null
    ? null
    : Math.floor(nowMs / 1000) - found.seconds;
}

/** A row's text cut at `max` characters on a word edge, and whether it was cut. */
export function excerpt(
  text: string,
  max = 280,
): { readonly shown: string; readonly cut: boolean } {
  if (text.length <= max) {
    return { cut: false, shown: text };
  }
  const head = text.slice(0, max);
  const edge = head.lastIndexOf(" ");
  return { cut: true, shown: `${(edge > max / 2 ? head.slice(0, edge) : head).trimEnd()}…` };
}

/** What a search hit says of how it ranked, in the scores overlordd gives: "keyword #1 · meaning #3 · score 0.033". */
export function scoreLine(row: MemoryRow): string | null {
  if (row.rank === null) {
    return null;
  }
  const parts = [
    row.lexical === null
      ? null
      : `keyword #${row.lexical.rank} (bm25 ${row.lexical.score.toFixed(2)})`,
    row.vector === null
      ? null
      : `meaning #${row.vector.rank} (cosine ${row.vector.score.toFixed(2)})`,
    row.rerank === null ? null : `rerank ${row.rerank.toFixed(2)}`,
    row.score === null ? null : `score ${row.score.toFixed(4)}`,
  ];
  return parts.filter((p) => p !== null).join(" · ");
}
