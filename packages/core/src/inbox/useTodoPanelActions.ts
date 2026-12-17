import type { TodoListed, TodoStateBody } from "@overlord/api/client/types.gen";
import { writeTodoInvestigate } from "@overlord/api/inbox/todoWrites";
import { usePanel } from "../panel/context";
import { stateWord } from "../vocab";
import { markTodo, NEEDS_REASON, undoTodo } from "./marks";
import { todoActionsText } from "./useTodoActions.i18n";

/** The states the panel's More offers past the closing ones: the triage states the user may set by hand. */
const MORE: readonly TodoStateBody["state"][] = ["in_progress", "ask", "error"];

/** The todo panel's own actions, beside the shared groups (`useTodoActions`): Investigate, More, and Undo. */
export function useTodoPanelActions(todo: TodoListed): {
  /** The triage states offered under More: not the todo's own. */
  readonly others: readonly TodoStateBody["state"][];
  readonly investigate: () => void;
  /** Marks the todo `state`; the two that need a reason ask for it first. */
  readonly markAs: (state: TodoStateBody["state"]) => void;
  readonly undo: () => void;
  /** A todo still new since it arrived has had no change to undo. */
  readonly nothingToUndo: boolean;
} {
  const { act, project, prompt, vocab } = usePanel();
  return {
    investigate: () =>
      act({
        failed: todoActionsText("investigateFailed", { id: todo.id }),
        label: todoActionsText("investigating", { id: todo.id }),
        run: () => writeTodoInvestigate(project, todo.id),
      }),
    markAs: (s) =>
      NEEDS_REASON.includes(s)
        ? prompt({
            act: (v) => markTodo(todo, { note: (v.note ?? "").trim(), state: s }, project, vocab),
            confirm: todoActionsText("mark"),
            fields: [{ label: todoActionsText("reason"), multiline: true, name: "note" }],
            title: todoActionsText("markTitle", {
              id: todo.id,
              state: stateWord(vocab, "todo", s),
            }),
          })
        : act(markTodo(todo, { state: s }, project, vocab)),
    nothingToUndo: todo.state === "new" && todo.state_ts <= todo.created_ts,
    others: MORE.filter((s) => s !== todo.state),
    undo: () => act(undoTodo(todo, project)),
  };
}
