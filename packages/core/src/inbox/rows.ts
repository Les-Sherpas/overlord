import type { TableTicket, TodoListed } from "@overlord/api/client/types.gen";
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
};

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
    task,
    taskStatus: task === null ? null : statusOf(task, facts),
    todo,
  };
}
