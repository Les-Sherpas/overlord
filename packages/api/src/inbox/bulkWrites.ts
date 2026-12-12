import { postApiTodosBulk } from "../client/sdk.gen";
import type { BulkBody, BulkResult } from "../client/types.gen";
import { messageOf } from "../errors";

/** The action a bulk call performs, as `POST /api/todos/bulk` takes it without its ids. */
export type BulkCall = Omit<BulkBody, "ids">;

/**
 * `call` over `ids`, one request per 1000 of them (20 for a hand-off, which waits on one notice per id): one request
 * for any selection a page or a few hundred matches make. Each id's outcome, in `ids` order. A request overlordd
 * refused as a whole (a sign-in lost, a bad body, Vigie silent) leaves its ids refused with its words.
 */
export async function writeTodosBulk(
  project: string,
  call: BulkCall,
  ids: readonly string[],
): Promise<BulkResult[]> {
  const size = call.action === "hand-off" ? 20 : 1000;
  const results: BulkResult[] = [];
  for (let from = 0; from < ids.length; from += size) {
    const chunk = ids.slice(from, from + size);
    try {
      const { data } = await postApiTodosBulk({
        body: { ...call, ids: chunk },
        query: { project },
        throwOnError: true,
      });
      results.push(...data.results);
    } catch (error) {
      const reason = messageOf(error);
      results.push(...chunk.map((id) => ({ error: reason, id, ok: false as const, status: 0 })));
    }
  }
  return results;
}
