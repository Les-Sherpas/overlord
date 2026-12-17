import type { MemoryPage, MemoryRow } from "@overlord/api/client/types.gen";
import { MEMORY_SOURCES, type MemorySource } from "@overlord/api/memory/query";
import type { Vocab } from "@overlord/api/vocab";
import { word } from "../vocab";
import { rowsText } from "./rows.i18n";

/** A source's label in the workspace's words: plural for the filter, `one` for a row's badge ("Task", "Note"). */
export function sourceLabel(source: MemorySource, vocab: Vocab, one = false): string {
  switch (source) {
    case "subject":
      return word(vocab, "ticket", { many: !one, sentence: true });
    case "note":
      return rowsText(one ? "note" : "notes");
    case "pin":
      return word(vocab, "pin", { many: !one, sentence: true });
    case "retain":
      return rowsText("retained");
    case "session":
      return rowsText(one ? "session" : "sessions");
  }
}

export const SOURCE_ORDER: readonly MemorySource[] = MEMORY_SOURCES;

/** How far back the time filter reaches. */
export const RANGES = [
  { id: "any", seconds: null },
  { id: "day", seconds: 86_400 },
  { id: "week", seconds: 7 * 86_400 },
  { id: "month", seconds: 30 * 86_400 },
] as const;

export type RangeId = (typeof RANGES)[number]["id"];

/** A range's label: in full, or `short` where a phone has no room for it. */
export function rangeLabel(range: RangeId, short = false): string {
  return rowsText(short ? SHORT_RANGE[range] : range);
}

const SHORT_RANGE = {
  any: "anyShort",
  day: "dayShort",
  month: "monthShort",
  week: "weekShort",
} as const satisfies Record<RangeId, string>;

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
    row.lexical === null ? null : rowsText("matchedWords", { rank: row.lexical.rank }),
    row.vector === null ? null : rowsText("meaning", { rank: row.vector.rank }),
  ].filter((p) => p !== null);
  return parts.length === 0 ? rowsText("bestMatch", { rank: row.rank }) : parts.join(" · ");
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
    found === undefined || found.seconds === null ? null : rangeLabel(found.id).toLowerCase(),
  ].filter((p) => p !== null);
  return parts.length === 0 ? null : parts.join(" · ");
}

/** A search stage overlordd did not run, in plain words: "meaning search off: the embedding model is still loading". */
function stageWords(stage: string | null, name: string): string | null {
  if (stage === null || stage === "used") {
    return null;
  }
  return stage.startsWith("skipped: ")
    ? rowsText("stageOff", { name, reason: stage.slice("skipped: ".length) })
    : rowsText("stage", { name, stage });
}

/**
 * What the page's count line says: the rows shown of those matching (a listing), or the hits (a search), then the
 * filters that narrow them (`filterWords`) and a stage the search went without.
 */
export function countLine(page: MemoryPage, shown: number, filters: string | null = null): string {
  const matching = page.total < page.docs;
  const listing =
    shown < page.total
      ? rowsText(matching ? "listedOfMatching" : "listedOf", { shown, total: page.total })
      : rowsText(matching ? "listedMatching" : "listed", { n: page.total });
  const main = page.query === "" ? listing : rowsText("hits", { n: shown, query: page.query });
  return [
    main,
    filters,
    stageWords(page.vector, rowsText("meaningSearch")),
    stageWords(page.rerank, rowsText("reranking")),
  ]
    .filter((p) => p !== null)
    .join(" · ");
}

/** The plain sentence that leads the page when memory is not the local index; the server's reason waits behind Details. */
export function unavailableSentence(backend: MemoryPage["backend"]): string {
  return rowsText(backend === "off" ? "off" : "remote");
}
