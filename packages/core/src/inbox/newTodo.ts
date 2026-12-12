import { writeNewTodo, writeTodosSeen } from "@overlord/api/inbox/todoWrites";
import type { Vocab } from "@overlord/api/vocab";
import type { Act } from "../panel/actions";
import type { Prompt } from "../panel/context";
import { word } from "../vocab";

/** Marking seen the todos `ids`: the unseen ones on screen. */
export function markSeenAct(ids: readonly string[], project: string): Act {
  return {
    failed: `mark ${ids.length} seen`,
    label: `${ids.length} marked seen`,
    run: () => writeTodosSeen(project, ids),
  };
}

/** The prompt for one of the user's own todos to send: its title and its text. */
export function newTodoPrompt(vocab: Vocab, project: string): Prompt {
  const noun = word(vocab, "todo");
  return {
    act: (v) => ({
      failed: `send the ${noun}`,
      label: `${noun} sent`,
      run: () => writeNewTodo(project, { text: v.text ?? "", title: v.title ?? "" }),
    }),
    confirm: "Send",
    fields: [
      { label: "Title", name: "title" },
      { label: "Text", multiline: true, name: "text" },
    ],
    title: `New ${noun}`,
  };
}
