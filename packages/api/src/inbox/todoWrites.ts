import {
  postApiTodosByIdHandOff,
  postApiTodosByIdInvestigate,
  postApiTodosByIdLevel,
  postApiTodosByIdPostpone,
  postApiTodosByIdState,
  postApiTodosByIdUndo,
  postApiTodosSeen,
  postApiTodosSend,
} from "../client/sdk.gen";
import type { PostponeWindow, Todo, TodoSendBody, TodoStateBody } from "../client/types.gen";

/** The writes on one todo, each a call that rejects when overlordd refuses it. */

/** `POST /api/todos/:id/state`: the todo set to `body.state`, with the reason (`body.note`) `ask` and `error` carry. */
export function writeTodoState(project: string, id: string, body: TodoStateBody) {
  return postApiTodosByIdState({ body, path: { id }, query: { project }, throwOnError: true });
}

/** `POST /api/todos/:id/undo`: the todo back to its state before its last change. */
export function writeTodoUndo(project: string, id: string) {
  return postApiTodosByIdUndo({ path: { id }, query: { project }, throwOnError: true });
}

/** `POST /api/todos/:id/hand-off`: the todo sent to the main session, in progress. */
export function writeTodoHandOff(project: string, id: string) {
  return postApiTodosByIdHandOff({ path: { id }, query: { project }, throwOnError: true });
}

/** `POST /api/todos/:id/postpone`: the todo hidden for `window`. */
export function writeTodoPostpone(project: string, id: string, window: PostponeWindow) {
  return postApiTodosByIdPostpone({
    body: { window },
    path: { id },
    query: { project },
    throwOnError: true,
  });
}

/** `POST /api/todos/:id/level`: the todo's priority set. */
export function writeTodoLevel(project: string, id: string, level: Todo["level"]) {
  return postApiTodosByIdLevel({
    body: { level },
    path: { id },
    query: { project },
    throwOnError: true,
  });
}

/** `POST /api/todos/:id/investigate`: the todo shown in progress, the owner looking into it. */
export function writeTodoInvestigate(project: string, id: string) {
  return postApiTodosByIdInvestigate({ path: { id }, query: { project }, throwOnError: true });
}

/** `POST /api/todos/seen`: the todos `ids` marked seen. */
export function writeTodosSeen(project: string, ids: readonly string[]) {
  return postApiTodosSeen({ body: { ids: [...ids] }, query: { project }, throwOnError: true });
}

/** `POST /api/todos/send`: one of the owner's own todos, sent. */
export function writeNewTodo(project: string, body: TodoSendBody) {
  return postApiTodosSend({ body, query: { project }, throwOnError: true });
}
