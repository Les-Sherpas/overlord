import type { Todo } from "@overlord/api/client/types.gen";

/**
 * The channels a todo rests on, each once, in the order its messages were cited; its own `channel` alone for a todo
 * that cites none (a scan finding's cited channel, read by the server off its source). A todo deduplicated from
 * several messages has several. `@/components/SourceMark` draws each.
 */
export function channelsOf(todo: Todo): string[] {
  return todo.sources.length === 0
    ? [todo.channel]
    : [...new Set(todo.sources.map((s) => s.channel))];
}
