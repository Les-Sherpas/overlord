import type { TodoListed } from "@overlord/api/client/types.gen";
import { usePanel } from "../panel/context";
import { stateWord, word } from "../vocab";
import type { Handlers } from "./actionTips";
import { closeTodo, postponeTodo, type RowHooks, sendTodo, sentToMain } from "./marks";
import { todoActionsText } from "./useTodoActions.i18n";

/**
 * What one todo's actions do, wherever it is drawn: a closing action or a postpone moves the todo off the list at
 * once (`onLeave`), a refusal or an Undo brings it back (`onStay`); an entry that would change nothing says why.
 */
export function useTodoActions(todo: TodoListed, { onLeave, onStay }: RowHooks): Handlers {
  const { act, project, vocab } = usePanel();
  const row = { onLeave, onStay, project, vocab };
  const main = word(vocab, "main-session", { sentence: true });
  return {
    count: 1,
    handOff: {
      run: () => act(sendTodo(todo, project, vocab)),
      why: sentToMain(todo) ? todoActionsText("alreadySent", { main }) : null,
    },
    mark: (s) => act(closeTodo(todo, s, row)),
    markWhy: (s) =>
      todo.state === s
        ? todoActionsText("alreadyMarked", { state: stateWord(vocab, "todo", s) })
        : null,
    postpone: (w) => act(postponeTodo(todo, w, row)),
    postponeWhy: (w) =>
      w.window === "forever" && todo.state === "postponed" && todo.postponed_until === null
        ? todoActionsText("alreadyForever")
        : null,
  };
}
