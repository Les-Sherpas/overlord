import type { PostponeWindow, Todo, TodoStateBody } from "@overlord/api/client/types.gen";
import type { TodoPatcher } from "@overlord/api/inbox/todoCache";
import {
  writeTodoHandOff,
  writeTodoLevel,
  writeTodoPostpone,
  writeTodoState,
  writeTodoUndo,
} from "@overlord/api/inbox/todoWrites";
import type { Vocab } from "@overlord/api/vocab";
import type { Act } from "../panel/actions";
import { stateWord, word } from "../vocab";
import { marksText } from "./marks.i18n";

/**
 * Marking one todo as `body.state`, as `overlord todo set-state` would: the Inbox panel's marks and the Brief's row
 * buttons. `body.note` is the reason a todo set to `ask` or `error` must carry (`NEEDS_REASON`): overlordd refuses
 * those two without.
 */
export function markTodo(
  todo: Pick<Todo, "id">,
  body: TodoStateBody,
  project: string,
  vocab: Vocab,
): Act {
  return {
    failed: marksText("markFailed", { id: todo.id, state: stateWord(vocab, "todo", body.state) }),
    label: `${todo.id} ${stateWord(vocab, "todo", body.state)}`,
    run: () => writeTodoState(project, todo.id, body),
  };
}

/** The states overlordd sets only with a reason: the user types it before the mark is sent. */
export const NEEDS_REASON: readonly TodoStateBody["state"][] = ["ask", "error"];

/** Putting one todo back to its state before its last change, as `overlord todo undo` would. */
export function undoTodo(todo: Pick<Todo, "id">, project: string): Act {
  return {
    failed: marksText("undoFailed", { id: todo.id }),
    label: marksText("undone", { id: todo.id }),
    run: () => writeTodoUndo(project, todo.id),
  };
}

/**
 * Sending one todo to the main session, as `overlord todo hand-off` does: one notice with the whole finding, the todo
 * `in_progress`. Undo puts the state back; the notice already sent is not recalled.
 */
export function sendTodo(todo: Pick<Todo, "id" | "title">, project: string, vocab: Vocab): Act {
  const main = word(vocab, "main-session", { sentence: true });
  return {
    failed: marksText("sendFailed", { id: todo.id, main }),
    label: marksText("sent", { main, title: todo.title }),
    pending: marksText("sending", { main }),
    run: () => writeTodoHandOff(project, todo.id),
    undo: undoTodo(todo, project),
    undoFor: ROW_UNDO_MS,
  };
}

/** Whether the todo is already with the main session: `in_progress` under the note a hand-off writes (`sent to …`). */
export function sentToMain(todo: Pick<Todo, "state" | "note">): boolean {
  return todo.state === "in_progress" && todo.note.startsWith("sent to");
}

/**
 * Whether the note is only the marker Vigie writes when a commitment starts, which its undo reads:
 * the Committed badge already says it, so the panel shows no stray `committed` line.
 */
export function isCommitNote(todo: Pick<Todo, "state" | "note">): boolean {
  return todo.state === "in_progress" && todo.note === "committed";
}

/**
 * The marks that close a todo from its row, in the user's order: stale (an hourglass run out, overtaken by time), noise (a
 * bell silenced: the scout was wrong, it was never a todo), done (the check every Done draws), cancelled (a ban, called
 * off; an X would read as hiding the row).
 */
export const CLOSING = ["stale", "noise", "done", "cancelled"] as const;
export type Closing = (typeof CLOSING)[number];

/** One postpone window and the user's words for it. */
export type Window = { readonly window: PostponeWindow; readonly label: string };

/** The user's words for the postpone windows, in `POSTPONE_WINDOWS`' order. */
export function windows(): readonly Window[] {
  return [
    { label: marksText("hour"), window: "1h" },
    { label: marksText("day"), window: "1d" },
    { label: marksText("week"), window: "1w" },
    { label: marksText("month"), window: "1m" },
    { label: marksText("forever"), window: "forever" },
  ];
}

/** How long a row action's Undo stays offered: one row is undone at once or not at all. */
export const ROW_UNDO_MS = 6000;

/** What a row does when its todo leaves the list, and when it comes back (a refusal, an Undo). */
export type RowHooks = {
  readonly onLeave?: ((todo: Todo) => void) | undefined;
  readonly onStay?: ((todo: Todo) => void) | undefined;
};

/** Where a row action runs: the workspace, its words, and the row's hooks. */
type RowContext = RowHooks & { readonly project: string; readonly vocab: Vocab };

/**
 * One row action that moves the todo off the list: `act` run, the row leaving at once (`onLeave`), back on a refusal
 * or an Undo (`onStay`), the toast offering Undo for `ROW_UNDO_MS`.
 */
function leaving(todo: Todo, a: Act, hooks: RowContext): Act {
  const undo = undoTodo(todo, hooks.project);
  return {
    ...a,
    run: () => {
      hooks.onLeave?.(todo);
      return a.run().catch((error: unknown) => {
        hooks.onStay?.(todo);
        throw error;
      });
    },
    undo: {
      ...undo,
      label: marksText("back", { title: todo.title }),
      run: () => {
        hooks.onStay?.(todo);
        return undo.run();
      },
    },
    undoFor: ROW_UNDO_MS,
  };
}

/** Closing one todo as `to` from its row: "Marked noise: <title>", with Undo. */
export function closeTodo(todo: Todo, to: Closing, row: RowContext): Act {
  const mark = markTodo(todo, { state: to }, row.project, row.vocab);
  return leaving(
    todo,
    {
      ...mark,
      label: marksText("marked", { state: stateWord(row.vocab, "todo", to), title: todo.title }),
    },
    row,
  );
}

/** Postponing one todo for one of `windows()`, as `overlord todo postpone` would, with Undo. */
export function postponeTodo(todo: Todo, { window, label }: Window, row: RowContext): Act {
  const { project } = row;
  return leaving(
    todo,
    {
      failed: marksText("postponeFailed", { id: todo.id }),
      label:
        window === "forever"
          ? marksText("postponedForever", { title: todo.title })
          : marksText("postponedFor", { title: todo.title, window: label }),
      run: () => writeTodoPostpone(project, todo.id, window),
    },
    row,
  );
}

/** A todo's level as the user reads it: `high`, `none`. */
export function levelName(level: Todo["level"]): string {
  switch (level) {
    case "CRITICAL":
      return marksText("levelCritical");
    case "HIGH":
      return marksText("levelHigh");
    case "MEDIUM":
      return marksText("levelMedium");
    case "LOW":
      return marksText("levelLow");
    default:
      return marksText("levelNone");
  }
}

/** `call`, the patch it was drawn with taken back when overlordd refuses it. */
function optimistic(rollback: () => void, call: () => Promise<unknown>): Promise<unknown> {
  return call().catch((error: unknown) => {
    rollback();
    throw error;
  });
}

/**
 * Setting one todo's level, as `overlord todo set-level` would: drawn at once, journalled, with Undo, which puts the
 * level it had back.
 */
export function levelTodo(
  todo: Pick<Todo, "id" | "title" | "level">,
  level: Todo["level"],
  project: string,
  patch: TodoPatcher,
): Act {
  const undo = undoTodo(todo, project);
  return {
    failed: marksText("levelFailed", { id: todo.id, level: levelName(level) }),
    label: marksText("priority", { level: levelName(level), title: todo.title }),
    run: () => optimistic(patch(todo.id, { level }), () => writeTodoLevel(project, todo.id, level)),
    undo: {
      ...undo,
      label: marksText("priorityBack", { level: levelName(todo.level), title: todo.title }),
      run: () => optimistic(patch(todo.id, { level: todo.level }), undo.run),
    },
    undoFor: ROW_UNDO_MS,
  };
}

/** The states a todo can be moved back to and stay on the list: not started (`new`) and in progress. */
export const OPEN_MARKS = ["new", "in_progress"] as const;
export type OpenMark = (typeof OPEN_MARKS)[number];

/** Moving one todo to an open state from its State menu: drawn at once, with Undo. */
export function openTodo(
  todo: Pick<Todo, "id" | "title" | "state">,
  to: OpenMark,
  row: RowContext & { readonly patch: TodoPatcher },
): Act {
  const { project, vocab, patch } = row;
  const mark = markTodo(todo, { state: to }, project, vocab);
  const undo = undoTodo(todo, project);
  return {
    ...mark,
    label: marksText("marked", { state: stateWord(vocab, "todo", to), title: todo.title }),
    run: () => optimistic(patch(todo.id, { state: to }), mark.run),
    undo: {
      ...undo,
      label: marksText("backTo", {
        state: stateWord(vocab, "todo", todo.state),
        title: todo.title,
      }),
      run: () => optimistic(patch(todo.id, { state: todo.state }), undo.run),
    },
    undoFor: ROW_UNDO_MS,
  };
}
