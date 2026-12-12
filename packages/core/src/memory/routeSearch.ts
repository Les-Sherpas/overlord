import { MEMORY_SOURCES, type MemorySource } from "@overlord/api/memory/query";
import { z } from "zod";
import type { RangeId } from "./rows";

/**
 * The Memory page's search in the URL, so Back comes back to the same search and filters and a link shares them: `q`
 * the submitted search, `source` the sources kept (comma-separated), `range` the time range. A value this page does not
 * know reads as its default.
 */
export const memorySearch = z.object({
  q: z.string().optional().catch(undefined),
  range: z.enum(["day", "week", "month"]).optional().catch(undefined),
  source: z.string().optional().catch(undefined),
});
export type MemorySearch = z.infer<typeof memorySearch>;

/** What narrows the Memory page's read: the submitted search (empty: list), the sources kept (none: all), the time range. */
export type MemoryFilter = {
  readonly searched: string;
  readonly sources: readonly MemorySource[];
  readonly range: RangeId;
};

/** The filter a URL's search holds; an unknown source is dropped, and the sources are kept in their filter order. */
export function memoryFilter(search: MemorySearch): MemoryFilter {
  const named = search.source?.split(",") ?? [];
  return {
    range: search.range ?? "any",
    searched: search.q?.trim() ?? "",
    sources: MEMORY_SOURCES.filter((s) => named.includes(s)),
  };
}

/** The URL search for `filter`: a default is left out (undefined drops it from the URL). */
export function memorySearchOf(filter: MemoryFilter): MemorySearch {
  return {
    q: filter.searched === "" ? undefined : filter.searched,
    range: filter.range === "any" ? undefined : filter.range,
    source:
      filter.sources.length === 0
        ? undefined
        : MEMORY_SOURCES.filter((s) => filter.sources.includes(s)).join(","),
  };
}
