import { queryOptions } from "@tanstack/react-query";
import { z } from "zod";
import { getApiTodos } from "./client/sdk.gen";
import { zTodoListed } from "./client/zod.gen";
import { LOADER_FRESH_MS } from "./snapshot";
import { todosKey } from "./todos";

/** The scout sources whose todos are inbound messages (`crates/overlord/src/api/routes/sources.rs`). */
export const MESSAGE_SOURCES = [
  "slack",
  "gmail-work",
  "gmail-perso",
  "whatsapp",
  "imessage",
] as const;

/** The open backlog read: every message that still waits on the user or is in hand, oldest first. */
const OPEN_LIMIT = 200;
/** The handled messages read: the most recent ones, for the answered and ignored groups. */
const CLOSED_LIMIT = 50;

/** Each row's `state` any string: a state a newer overlordd adds is one row, never a page that fails to parse. */
const zMessagesPage = z.object({ items: z.array(zTodoListed.extend({ state: z.string() })) });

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
        responseValidator: async (data) => {
          await zMessagesPage.parseAsync(data);
        },
        signal,
        throwOnError: true,
      })
    ).data.items;
  return queryOptions({
    queryFn: async ({ signal }) => {
      const [open, closed] = await Promise.all([
        read("needs,hand,later", "-age", OPEN_LIMIT, signal),
        read("closed", "age", CLOSED_LIMIT, signal),
      ]);
      return { closed, open };
    },
    queryKey: [...todosKey(project), "messages"],
    staleTime: LOADER_FRESH_MS,
  });
}
