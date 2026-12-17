import { writeNewTodo, writeTodosSeen } from "@overlord/api/inbox/todoWrites";
import type { Vocab } from "@overlord/api/vocab";
import type { Act } from "../panel/actions";
import type { Prompt } from "../panel/context";
import { word } from "../vocab";
import { newTodoText } from "./newTodo.i18n";

/** Marking seen the todos `ids`: the unseen ones on screen. */
export function markSeenAct(ids: readonly string[], project: string): Act {
  return {
    failed: newTodoText("markSeenFailed", { n: ids.length }),
    label: newTodoText("markedSeen", { n: ids.length }),
    run: () => writeTodosSeen(project, ids),
  };
}

/** The prompt for one of the user's own todos to send: its title and its text. */
export function newTodoPrompt(vocab: Vocab, project: string): Prompt {
  const noun = word(vocab, "todo");
  return {
    act: (v) => ({
      failed: newTodoText("sendFailed", { todo: noun }),
      label: newTodoText("sent", { todo: noun }),
      run: () => writeNewTodo(project, { text: v.text ?? "", title: v.title ?? "" }),
    }),
    confirm: newTodoText("send"),
    fields: [
      { label: newTodoText("title"), name: "title" },
      { label: newTodoText("text"), multiline: true, name: "text" },
    ],
    title: newTodoText("newTitle", { todo: noun }),
  };
}
