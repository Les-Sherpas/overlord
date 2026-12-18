import type { TodoListed } from "@overlord/api/client/types.gen";
import { zTodos } from "@overlord/api/client/zod.gen";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import type { Handlers } from "@overlord/core/inbox/actionTips";
import { fn } from "storybook/test";

/** The snapshot fixture's todos, for stories. */
export const TODOS: readonly TodoListed[] = zTodos.parse(fixture.todos);

const [FIRST] = TODOS;
if (FIRST === undefined) {
  throw new Error("the snapshot fixture lists no todo");
}
/** One todo, for the stories of what draws or acts on one. */
export const TODO: TodoListed = FIRST;

/** What the todo actions run, every one a spy; Stale disabled with its reason, as on a todo already stale. */
export const HANDLERS: Handlers = {
  count: 1,
  handOff: { run: fn(), why: null },
  mark: fn(),
  markWhy: (state) => (state === "stale" ? "It is stale already." : null),
  postpone: fn(),
  postponeWhy: () => null,
};
