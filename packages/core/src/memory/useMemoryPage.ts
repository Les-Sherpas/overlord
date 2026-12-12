import type { MemoryPage, MemoryRow } from "@overlord/api/client/types.gen";
import { messageOf } from "@overlord/api/errors";
import { type MemorySource, memoryQuery, useDeleteMemoryRow } from "@overlord/api/memory/query";
import { keepPreviousData, useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { type RangeId, rangeSince } from "./rows";

/** What the Memory page shows and does: the filter's state, the page read for it and the delete flow, no markup. */
export type MemoryPageModel = {
  /** The text in the box, and the search it was last submitted as. */
  readonly draft: string;
  readonly setDraft: (draft: string) => void;
  readonly submit: () => void;
  readonly clear: () => void;
  readonly searched: string;
  readonly sources: readonly MemorySource[];
  readonly toggleSource: (source: MemorySource) => void;
  readonly range: RangeId;
  readonly setRange: (range: RangeId) => void;
  readonly page: MemoryPage | undefined;
  readonly failure: string | null;
  readonly loading: boolean;
  /** The row a delete is asked for, until it is confirmed or dropped. */
  readonly asking: MemoryRow | null;
  readonly ask: (row: MemoryRow | null) => void;
  readonly confirmDelete: () => Promise<string | null>;
};

/**
 * The Memory page's state. A search runs when submitted, not on each key: a ranking embeds the query. The time
 * filter's lower bound is fixed when the range is picked, so the read is stable until the range changes.
 */
export function useMemoryPage(project: string, nowMs: () => number): MemoryPageModel {
  const [draft, setDraft] = useState("");
  const [searched, setSearched] = useState("");
  const [sources, setSources] = useState<readonly MemorySource[]>([]);
  const [range, setRangeState] = useState<RangeId>("any");
  const [since, setSince] = useState<number | null>(null);
  const [asking, ask] = useState<MemoryRow | null>(null);
  const del = useDeleteMemoryRow(project);
  const read = useQuery({
    ...memoryQuery(project, { q: searched, since, sources }),
    placeholderData: keepPreviousData,
  });
  return {
    ask,
    asking,
    clear: () => {
      setDraft("");
      setSearched("");
    },
    confirmDelete: async () => {
      if (asking === null) {
        return null;
      }
      try {
        await del(asking);
        ask(null);
        return null;
      } catch (thrown) {
        return messageOf(thrown);
      }
    },
    draft,
    failure: read.error === null ? null : messageOf(read.error),
    loading: read.isFetching,
    page: read.data,
    range,
    searched,
    setDraft,
    setRange: (next) => {
      setRangeState(next);
      setSince(rangeSince(next, nowMs()));
    },
    sources,
    submit: () => setSearched(draft.trim()),
    toggleSource: (source) =>
      setSources((was) =>
        was.includes(source) ? was.filter((s) => s !== source) : [...was, source],
      ),
  };
}
