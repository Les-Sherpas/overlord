import { type QueryClient, queryOptions } from "@tanstack/react-query";
import { getApiTodos } from "./client/sdk.gen";
import type { SourceIcon } from "./client/types.gen";
import { LOADER_FRESH_MS, snapshotQuery } from "./snapshot";
import { todosKey, todosOn } from "./todos";

/** The scout sources whose todos are inbound messages, checked against the server's own list (`SourceIcon["source"]`). */
export const MESSAGE_SOURCES = [
  "slack",
  "gmail-work",
  "gmail-perso",
  "whatsapp",
  "imessage",
] as const satisfies readonly SourceIcon["source"][];

/** The open backlog read: the messages that still wait on the user or are in hand, oldest first, at most this many. */
const OPEN_LIMIT = 200;
/** The handled messages read: the most recent ones, for the answered and ignored groups. */
const CLOSED_LIMIT = 50;

/**
 * The messages the Messages page draws: two reads of `GET /api/todos` over the scout sources, the open bands oldest
 * first and the closed band newest first (answered and ignored ones). It hangs under the todos' key root, so the
 * change stream's todo topic re-reads it.
 */
export function messagesQuery(project: string) {
  const read = async (band: string, sort: string, limit: number, signal: AbortSignal) =>
    (
      await getApiTodos({
        query: { band, limit, project, sort, source: MESSAGE_SOURCES.join(",") },
        signal,
        throwOnError: true,
      })
    ).data;
  return queryOptions({
    queryFn: async ({ signal }) => {
      const [open, closed] = await Promise.all([
        read("needs,hand,later", "-age", OPEN_LIMIT, signal),
        read("closed", "age", CLOSED_LIMIT, signal),
      ]);
      // Past `OPEN_LIMIT` the newest open ones are not read: `openTotal` lets the page say how many it shows.
      return { closed: closed.items, open: open.items, openTotal: open.total };
    },
    queryKey: [...todosKey(project), "messages"],
    staleTime: LOADER_FRESH_MS,
  });
}

/** Warm the Messages page: the snapshot, then, while Vigie is on, the messages; Vigie off, no todo is read. */
export async function prefetchMessages(queryClient: QueryClient, project: string): Promise<void> {
  await queryClient.prefetchQuery(snapshotQuery(project));
  const snapshot = queryClient.getQueryData(snapshotQuery(project).queryKey);
  if (snapshot !== undefined && todosOn(snapshot)) {
    await queryClient.prefetchQuery(messagesQuery(project));
  }
}
