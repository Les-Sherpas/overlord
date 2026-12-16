import type { TableTicket, TodoListed } from "@overlord/api/client/types.gen";
import { isMessageSource } from "@overlord/api/messages";
import { MESSAGE_STATES, type MessageState, messageStateOf } from "../messages/rows";
import type { StatusKey, TicketFacts } from "../sessions/status";
import { statusOf } from "../sessions/status";
import type { Band } from "./bands";
import { channelsOf } from "./sources";

/** One row of the Inbox table: the todo and what the page derives from it. */
export type TodoRow = {
  readonly todo: TodoListed;
  readonly band: Band;
  readonly channels: readonly string[];
  /** The ticket carrying it, the first linked one the snapshot has; null for none. */
  readonly task: TableTicket | null;
  readonly taskStatus: StatusKey | null;
  /** Where an inbound message stands on its reply (`messageStateOf`); null for a todo no messaging scout found. */
  readonly reply: MessageState | null;
};

/**
 * The page's rows grouped by reply in the groups' order (to answer, answered, ignored, then the todos that are no
 * message), each group in the server's order: the table groups rows in the order it meets them, and the server sorted
 * them by another key.
 */
export function inReplyOrder(rows: readonly TodoRow[]): TodoRow[] {
  const rank = (r: TodoRow) =>
    r.reply === null ? MESSAGE_STATES.length : MESSAGE_STATES.indexOf(r.reply);
  return rows.toSorted((a, b) => rank(a) - rank(b));
}

/** The table row of `todo`: its channels, and the ticket carrying it (the first of `subjects` it names) with its status. */
export function todoRowOf(
  todo: TodoListed,
  subjects: readonly TableTicket[],
  facts: TicketFacts,
): TodoRow {
  const task = subjects.find((s) => todo.subjects.includes(s.slug)) ?? null;
  return {
    band: todo.band,
    channels: channelsOf(todo),
    reply: isMessageSource(todo.source) ? messageStateOf(todo) : null,
    task,
    taskStatus: task === null ? null : statusOf(task, facts),
    todo,
  };
}
