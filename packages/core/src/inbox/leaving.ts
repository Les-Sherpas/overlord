import type { Todo } from "@overlord/api/client/types.gen";
import { useState } from "react";

/** What a list does with a row's key as it goes (`leave`), comes back (`restore`) or has moved on (`settle`): the list's own marks. */
export type RowMotion = {
  readonly leave: (key: string) => void;
  readonly restore: (key: string) => void;
  readonly settle: (key: string) => void;
};

/** What a todo's row action changes: a refetch that lists it with another signature shows it changed, not stale. */
function signature(t: Pick<Todo, "state" | "state_ts" | "postponed_until">): string {
  return `${t.state}:${t.state_ts}:${t.postponed_until ?? ""}`;
}

/**
 * The rows a row action just moved off the list, hidden at once while the read still lists them as they were: the
 * refetch the action triggers drops them (the default view hides closed todos), and a read that lists one changed (an
 * Undo, a filter showing closed todos) shows it again. `leave` hides a todo, `stay` brings it back (a refusal, an Undo);
 * both mark the row in `motion`, so it fades out and the rows below close up, and comes back with a gap and a tint.
 */
export function useLeaving<T extends Todo>(
  rows: readonly T[],
  motion: RowMotion,
): {
  readonly visible: readonly T[];
  readonly leave: (todo: Todo) => void;
  readonly stay: (todo: Todo) => void;
} {
  const [gone, setGone] = useState<ReadonlyMap<string, string>>(new Map());
  // A hidden todo the read no longer lists as it was is the server's to show (or not): stop hiding it.
  const kept = [...gone].filter(([id, sig]) =>
    rows.some((t) => t.id === id && signature(t) === sig),
  );
  if (kept.length !== gone.size) {
    setGone(new Map(kept));
  }
  return {
    leave: (todo) => {
      motion.leave(todo.id);
      setGone((g) => new Map(g).set(todo.id, signature(todo)));
    },
    stay: (todo) => {
      motion.restore(todo.id);
      setGone((g) => {
        const next = new Map(g);
        next.delete(todo.id);
        return next;
      });
    },
    visible: gone.size === 0 ? rows : rows.filter((t) => gone.get(t.id) !== signature(t)),
  };
}
