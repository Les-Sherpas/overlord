/**
 * A ticket's history (`GET /api/tickets/{slug}/history`), over the generated client: the newest page first, each page
 * naming the cursor (`next_before`) of the older one. The snapshot's `history_head` says when something was appended,
 * so the pages a reader loaded are re-read in place when it moves.
 */

import { type InfiniteData, infiniteQueryOptions } from "@tanstack/react-query";
import { getApiTicketsBySlugHistoryInfiniteQueryKey } from "../client/@tanstack/react-query.gen";
import { getApiTicketsBySlugHistory } from "../client/sdk.gen";
import type {
  GetApiTicketsBySlugHistoryData,
  HistoryEntry,
  HistoryPage,
} from "../client/types.gen";

export type { HistoryEntry, HistoryPage };
/** Every page a reader loaded, newest first (`entries` of each, in order). */
export type HistoryPages = InfiniteData<HistoryPage>;

/** Entries a page holds: the server's default. */
export const HISTORY_PAGE = 50;

/** The history read's key for `project` and `slug`, whatever the head: invalidating it drops every head's cache. */
export function ticketHistoryKey(project: string, slug: string) {
  return getApiTicketsBySlugHistoryInfiniteQueryKey({
    path: { slug },
    query: { limit: HISTORY_PAGE, project },
  });
}

/**
 * The history of ticket `slug`, newest page first, the older ones read by `fetchNextPage` until a page names no
 * `next_before`. The key holds no head: a moved head refetches the pages already loaded in place, so a reader keeps
 * their list and their place.
 */
export function ticketHistoryQuery(project: string, slug: string) {
  const read = async ({
    pageParam,
    signal,
  }: {
    pageParam: string | undefined;
    signal: AbortSignal;
  }) => {
    const { data } = await getApiTicketsBySlugHistory({
      path: { slug },
      query: {
        ...(pageParam === undefined ? {} : { before: pageParam }),
        limit: HISTORY_PAGE,
        project,
      },
      signal,
      throwOnError: true,
    });
    return data;
  };
  return infiniteQueryOptions<
    HistoryPage,
    Error,
    HistoryPages,
    readonly unknown[],
    string | undefined
  >({
    getNextPageParam: (last) => last.next_before ?? undefined,
    initialPageParam: undefined,
    queryFn: read,
    queryKey: ticketHistoryKey(project, slug),
  });
}

/** The entries every loaded page holds, newest first, and whether the oldest page is the ticket's first. */
export function historyEntries(data: HistoryPages | undefined): {
  readonly entries: readonly HistoryEntry[];
  readonly atStart: boolean;
} {
  if (data === undefined) {
    return { atStart: false, entries: [] };
  }
  return {
    atStart: data.pages.at(-1)?.next_before == null,
    entries: data.pages.flatMap((page) => page.entries),
  };
}

/** What the history read takes besides its path: the project and the page size. */
export type HistoryQuery = NonNullable<GetApiTicketsBySlugHistoryData["query"]>;
