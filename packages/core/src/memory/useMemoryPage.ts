import type { MemoryPage, MemoryRow } from "@overlord/api/client/types.gen";
import { messageOf } from "@overlord/api/errors";
import { type MemorySource, memoryQuery, useDeleteMemoryRow } from "@overlord/api/memory/query";
import { keepPreviousData, useInfiniteQuery } from "@tanstack/react-query";
import { useRef, useState } from "react";
import type { MemoryFilter } from "./routeSearch";
import { type RangeId, rangeSince, SOURCE_ORDER } from "./rows";
import { memoryPageText } from "./useMemoryPage.i18n";

/** What the Memory page shows and does: the filter's state, the page read for it and the delete flow, no markup. */
export type MemoryPageModel = {
  /** The text in the box, and the search it was last submitted as. */
  readonly draft: string;
  readonly setDraft: (draft: string) => void;
  readonly submit: () => void;
  readonly clear: () => void;
  readonly searched: string;
  readonly sources: readonly MemorySource[];
  readonly setSources: (sources: readonly MemorySource[]) => void;
  readonly range: RangeId;
  readonly setRange: (range: RangeId) => void;
  /** Whether a source or a time range narrows the read. */
  readonly filtered: boolean;
  /** Drop the sources and the time range (the search stays). */
  readonly clearFilters: () => void;
  /** The newest page read (what the backend is, the totals, the search stages), and every row loaded so far. */
  readonly page: MemoryPage | undefined;
  readonly rows: readonly MemoryRow[];
  /** Why the read failed; kept while a retry of the same read is under way, so its Retry stays where it was. */
  readonly failure: string | null;
  /** A retry of the failed read is under way. */
  readonly retrying: boolean;
  /** True while a new search or filter is read and the previous rows still show. */
  readonly loading: boolean;
  /** Rows of the listing remain past those loaded. */
  readonly hasMore: boolean;
  readonly loadMore: () => void;
  readonly loadingMore: boolean;
  /** Read again what failed: the first page, or the next one. Nothing while a retry is under way. */
  readonly retry: () => void;
  /** The row a delete is asked for, until it is confirmed or dropped. */
  readonly asking: MemoryRow | null;
  readonly ask: (row: MemoryRow | null) => void;
  readonly confirmDelete: () => Promise<void>;
  readonly deleting: boolean;
  /** Why the last confirmed delete failed; null once none is asked or it went through. */
  readonly deleteFailure: string | null;
  /** What to announce after a delete went through. */
  readonly notice: string | null;
};

/**
 * The Memory page's state. The search, sources and range are `filter`, the route's (Back restores them, a link shares
 * them); every change goes out through `onFilter`. A search runs when submitted, not on each key: a ranking embeds the
 * query. The time filter's lower bound is fixed when the range changes, so the read is stable until it changes again.
 * A listing loads a page at a time and keeps what it loaded; a new search or filter starts over.
 */
export function useMemoryPage(
  project: string,
  nowMs: () => number,
  filter: MemoryFilter,
  onFilter: (next: MemoryFilter) => void,
): MemoryPageModel {
  const { searched, sources, range } = filter;
  const [draft, setDraft] = useState(searched);
  const [seen, setSeen] = useState(searched);
  if (seen !== searched) {
    // The search changed under the box (Back, a link): the box shows it.
    setSeen(searched);
    setDraft(searched);
  }
  const [anchor, setAnchor] = useState(() => ({ range, since: rangeSince(range, nowMs()) }));
  let since = anchor.since;
  if (anchor.range !== range) {
    since = rangeSince(range, nowMs());
    setAnchor({ range, since });
  }
  const [asking, setAsking] = useState<MemoryRow | null>(null);
  const [deleting, setDeleting] = useState(false);
  const [deleteFailure, setDeleteFailure] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const confirming = useRef(false);
  const del = useDeleteMemoryRow(project);
  const read = useInfiniteQuery({
    ...memoryQuery(project, { q: searched, since, sources }),
    placeholderData: keepPreviousData,
  });
  // A first read that failed loses its error while it is read again; the failure stays until the retry settles.
  const errorNow = read.error === null ? null : messageOf(read.error);
  const [lastFailure, setLastFailure] = useState<string | null>(null);
  if (errorNow !== null && lastFailure !== errorNow) {
    setLastFailure(errorNow);
  } else if (errorNow === null && !read.isFetching && lastFailure !== null) {
    setLastFailure(null);
  }
  const failure = errorNow ?? (read.isFetching ? lastFailure : null);
  const retrying = failure !== null && read.isFetching;
  const pages = read.data?.pages ?? [];
  const change = (next: Partial<MemoryFilter>) => onFilter({ ...filter, ...next });
  return {
    ask: (row) => {
      setDeleteFailure(null);
      setNotice(null);
      setAsking(row);
    },
    asking,
    clear: () => {
      setDraft("");
      change({ searched: "" });
    },
    clearFilters: () => change({ range: "any", sources: [] }),
    confirmDelete: async () => {
      if (asking === null || confirming.current) {
        return;
      }
      confirming.current = true;
      setDeleting(true);
      try {
        await del(asking);
        setAsking(null);
        setNotice(memoryPageText("deleted"));
      } catch (thrown) {
        setDeleteFailure(messageOf(thrown));
      } finally {
        confirming.current = false;
        setDeleting(false);
      }
    },
    deleteFailure,
    deleting,
    draft,
    failure,
    filtered: sources.length > 0 || range !== "any",
    hasMore: read.hasNextPage,
    loadMore: () => {
      if (read.hasNextPage && !read.isFetchingNextPage) {
        void read.fetchNextPage();
      }
    },
    loading: read.isFetching && !read.isFetchingNextPage,
    loadingMore: read.isFetchingNextPage,
    notice,
    page: pages.at(-1),
    range,
    retry: () => {
      if (!retrying) {
        void (read.isFetchNextPageError ? read.fetchNextPage() : read.refetch());
      }
    },
    retrying,
    rows: pages.flatMap((p) => p.rows),
    searched,
    setDraft,
    setRange: (next) => change({ range: next }),
    setSources: (next) => change({ sources: SOURCE_ORDER.filter((s) => next.includes(s)) }),
    sources,
    submit: () => change({ searched: draft.trim() }),
  };
}
