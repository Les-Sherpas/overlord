import type { MemoryPage, MemoryRow } from "@overlord/api/client/types.gen";
import { MEMORY_SOURCES, type MemorySource } from "@overlord/api/memory/query";
import type { Vocab } from "@overlord/api/vocab";
import { word } from "../vocab";

/** A source's label in the workspace's words: plural for the filter, `one` for a row's badge ("Task", "Note"). */
export function sourceLabel(source: MemorySource, vocab: Vocab, one = false): string {
  switch (source) {
    case "subject":
      return word(vocab, "ticket", { many: !one, sentence: true });
    case "note":
      return one ? "Note" : "Notes";
    case "pin":
      return one ? "Pin" : "Pins";
    case "retain":
      return "Retained";
    case "session":
      return one ? "Session" : "Sessions";
  }
}

export const SOURCE_ORDER: readonly MemorySource[] = MEMORY_SOURCES;

/** How far back the time filter reaches: `label` in full, `short` where a phone has no room for it. */
export const RANGES = [
  { id: "any", label: "Any time", short: "Any time", seconds: null },
  { id: "day", label: "Last 24 hours", short: "24 hours", seconds: 86_400 },
  { id: "week", label: "Last 7 days", short: "7 days", seconds: 7 * 86_400 },
  { id: "month", label: "Last 30 days", short: "30 days", seconds: 30 * 86_400 },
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

/** A row's badge: its source in the workspace's words, singular; a source this client does not know as overlordd names it. */
export function rowSourceLabel(source: string, vocab: Vocab): string {
  const known = SOURCE_ORDER.find((s) => s === source);
  return known === undefined ? source : sourceLabel(known, vocab, true);
}

/** What a search hit says of how it ranked, in plain words: "matched words #1 · meaning #3"; null for a listed row. */
export function scoreLine(row: MemoryRow): string | null {
  if (row.rank === null) {
    return null;
  }
  const parts = [
    row.lexical === null ? null : `matched words #${row.lexical.rank}`,
    row.vector === null ? null : `meaning #${row.vector.rank}`,
  ].filter((p) => p !== null);
  return parts.length === 0 ? `best match #${row.rank}` : parts.join(" · ");
}

/** The numbers behind `scoreLine`, as overlordd gives them: "bm25 -3.20 · cosine 0.81 · rerank 0.91 · score 0.0327". */
export function scoreDetail(row: MemoryRow): string | null {
  if (row.rank === null) {
    return null;
  }
  return [
    row.lexical === null ? null : `bm25 ${row.lexical.score.toFixed(2)}`,
    row.vector === null ? null : `cosine ${row.vector.score.toFixed(2)}`,
    row.rerank === null ? null : `rerank ${row.rerank.toFixed(2)}`,
    row.score === null ? null : `score ${row.score.toFixed(4)}`,
  ]
    .filter((p) => p !== null)
    .join(" · ");
}

/**
 * The filters that narrow the read, in the count line's words: the sources kept, then the time range ("Retained, Notes ·
 * last 7 days"); null when none does. A phone scrolls the chips that hold them out of sight, so the count line names them.
 */
export function filterWords(
  sources: readonly MemorySource[],
  range: RangeId,
  vocab: Vocab,
): string | null {
  const kept = SOURCE_ORDER.filter((s) => sources.includes(s)).map((s) => sourceLabel(s, vocab));
  const found = RANGES.find((r) => r.id === range);
  const parts = [
    kept.length === 0 ? null : kept.join(", "),
    found === undefined || found.seconds === null ? null : found.label.toLowerCase(),
  ].filter((p) => p !== null);
  return parts.length === 0 ? null : parts.join(" · ");
}

/** A search stage overlordd did not run, in plain words: "meaning search off: the embedding model is still loading". */
function stageWords(stage: string | null, name: string): string | null {
  if (stage === null || stage === "used") {
    return null;
  }
  return stage.startsWith("skipped: ")
    ? `${name} off: ${stage.slice("skipped: ".length)}`
    : `${name}: ${stage}`;
}

/**
 * What the page's count line says: the rows shown of those matching (a listing), or the hits (a search), then the
 * filters that narrow them (`filterWords`) and a stage the search went without.
 */
export function countLine(page: MemoryPage, shown: number, filters: string | null = null): string {
  const matching = page.total < page.docs ? "matching " : "";
  const rows = page.total === 1 ? "row" : "rows";
  const listing =
    shown < page.total
      ? `${shown} of ${page.total} ${matching}rows, newest first`
      : `${page.total} ${matching}${rows}, newest first`;
  const main =
    page.query === "" ? listing : `${shown} ${shown === 1 ? "hit" : "hits"} for “${page.query}”`;
  return [
    main,
    filters,
    stageWords(page.vector, "meaning search"),
    stageWords(page.rerank, "reranking"),
  ]
    .filter((p) => p !== null)
    .join(" · ");
}

/** The plain sentence that leads the page when memory is not the local index; the server's reason waits behind Details. */
export function unavailableSentence(backend: MemoryPage["backend"]): string {
  return backend === "off"
    ? "Memory is off. Turn it on in Settings › Sessions."
    : "Memory lives in Hindsight, so its rows can't be browsed here. Choose the local index in Settings › Sessions to browse them.";
}
