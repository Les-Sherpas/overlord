import type { Snapshot, TodoCounts, TodoListed } from "@overlord/api/client/types.gen";
import { useEffect } from "react";
import { ticketFacts } from "../sessions/status";
import { pageCount } from "../table/pages";
import { type RowMotion, useLeaving } from "./leaving";
import { todoRowOf } from "./rows";

/** The paging the route keeps in the URL: the page on screen, its size, and how to go to another. */
export type Paging = {
  readonly page: number;
  readonly size: number;
  /** The page asked for is still on its way: the one before stays on screen meanwhile. */
  readonly loading: boolean;
  readonly onPage: (page: number) => void;
  readonly onSize: (size: number) => void;
};

/**
 * What the Inbox page draws, derived from the server's page: the table rows with the ticket carrying each todo, minus
 * the rows a row action just moved off the list (`leave`/`stay`: they go at once, the panel still reads them until the
 * refetch drops them); the todo whose panel is open; the page the pager is on, sent back to the last one that holds
 * rows when a bookmark or the last closed rows leave it past the end.
 */
export function useInboxPage({
  snapshot,
  rows,
  total,
  counts,
  paging,
  shown,
  motion,
}: {
  readonly snapshot: Snapshot;
  /** The page the server just drew, in its order. */
  readonly rows: readonly TodoListed[];
  readonly total: number;
  readonly counts: TodoCounts | undefined;
  readonly paging: Paging;
  /** The todo whose panel is open, by its id; null when none is. */
  readonly shown: string | null;
  readonly motion: RowMotion;
}) {
  const facts = ticketFacts(snapshot);
  const subjects = snapshot.table.subjects;
  const { visible, leave, stay } = useLeaving(rows, motion);
  const all = rows.map((todo) => todoRowOf(todo, subjects, facts));
  const drawn = visible === rows ? all : all.filter((r) => visible.includes(r.todo));
  const openRow = shown === null ? null : (all.find((r) => r.todo.id === shown) ?? null);
  const { page, size, onPage } = paging;
  const pages = pageCount(total, size);
  const past = counts !== undefined && !paging.loading && page > pages;
  useEffect(() => {
    if (past) {
      onPage(pages);
    }
  }, [past, pages, onPage]);
  // The band counts carry no band filter, so their sum is the workspace's whole list: zero means nothing to add one to.
  const held =
    counts === undefined ? undefined : Object.values(counts.band).reduce((n, one) => n + one, 0);
  return { drawn, held, leave, openRow, page: Math.min(page, pages), stay };
}
