import type { Todo, TodoMatches, TodoStateBody } from "@overlord/api/client/types.gen";
import type { BulkCall } from "@overlord/api/inbox/bulkWrites";
import { writeTodosBulk } from "@overlord/api/inbox/bulkWrites";
import { matchingTodos } from "@overlord/api/todos";
import type { Vocab } from "@overlord/api/vocab";
import type { Act } from "../panel/actions";
import { usePanel } from "../panel/context";
import type { View } from "../table/view";
import { stateWord, word } from "../vocab";
import type { Handlers } from "./actionTips";
import type { RowMotion } from "./leaving";
import { levelName } from "./marks";

/** What a bulk action reads of a todo: which it is, and whether the action would change it (a todo or a match). */
type Target = Pick<TodoMatches[number], "id" | "state" | "postponed_until" | "level">;

/** Undo only touches the original successes, and acknowledges each restored row before refetch. */
function bulkUndo(project: string, ids: readonly string[], vocab: Vocab, motion?: RowMotion): Act {
  const total = ids.length;
  let restored = 0;
  const refused: string[] = [];
  let reason = "";
  return {
    failed: `undo the change to ${total} ${word(vocab, "todo", { count: total })}`,
    label: "put back",
    outcome: () => ({
      label:
        refused.length === 0
          ? `${restored} ${word(vocab, "todo", { count: restored })} put back`
          : `${restored} of ${total} put back; ${refused.length} refused (${refused.join(", ")}): ${reason}`,
    }),
    run: async () => {
      for (const result of await writeTodosBulk(project, { action: "undo" }, ids)) {
        if (result.ok) {
          restored += 1;
          motion?.restore(result.id);
        } else {
          refused.push(result.id);
          reason ||= result.error;
        }
      }
      if (restored === 0) {
        throw new Error(`all refused: ${reason}`);
      }
    },
  };
}

/**
 * One action over several todos, in one call to overlordd per 1000 of them, under one toast. A todo the action
 * would leave as it is (already done, already postponed for good) is not sent: overlordd journals even a call that
 * changes nothing, and Undo would then take back that todo's previous, real change. The answer says which todos the
 * action changed, and Undo puts back exactly those, a refusal among the others included: "10 of 12 postponed; 2
 * refused (E, F): …" still offers it. Only when every todo is refused does the toast say the action failed. `todos`
 * is the chosen ones, or how to read them when they reach past the page (every todo the view matches): `count` names
 * them until they are read.
 * The todos it changed are marked in `motion` as it ends, so the rows the refetch drops fade out and the others close
 * up. Undo marks only the todos it put back, and reports any refusals separately.
 */
export function bulkAct(args: {
  readonly todos: readonly Target[] | (() => Promise<readonly Target[]>);
  readonly count: number;
  /** A todo this action would not change. */
  readonly same: (todo: Target) => boolean;
  readonly verb: string;
  readonly vocab: Vocab;
  readonly project: string;
  readonly call: BulkCall;
  readonly motion?: RowMotion | undefined;
}): Act {
  const { todos, count, same, verb, vocab, project, call, motion } = args;
  const noun = (n: number) => word(vocab, "todo", { count: n });
  let ids: string[] = [];
  let skipped = 0;
  const changed: string[] = [];
  const refused: string[] = [];
  let reason = "";
  return {
    failed: `change ${count} ${noun(count)}`,
    label: `${count} ${noun(count)} ${verb}`,
    outcome: () => {
      const left = skipped === 0 ? "" : `; ${skipped} already so`;
      if (refused.length === 0) {
        return {
          label: `${changed.length} ${noun(changed.length)} ${verb}${left}`,
          ...(changed.length === 0 ? {} : { undo: bulkUndo(project, changed, vocab, motion) }),
        };
      }
      return {
        label: `${changed.length} of ${ids.length} ${verb}; ${refused.length} refused (${refused.join(", ")}): ${reason}${left}`,
        undo: bulkUndo(project, changed, vocab, motion),
      };
    },
    run: async () => {
      const chosen = typeof todos === "function" ? await todos() : todos;
      ids = chosen.filter((t) => !same(t)).map((t) => t.id);
      skipped = chosen.length - ids.length;
      for (const r of await writeTodosBulk(project, call, ids)) {
        if (r.ok) {
          changed.push(r.id);
        } else {
          refused.push(r.id);
          reason ||= r.error;
        }
      }
      if (ids.length > 0 && changed.length === 0) {
        throw new Error(`all refused: ${reason}`);
      }
      for (const id of changed) {
        motion?.leave(id);
      }
    },
  };
}

/** What the selection bar's actions run on: the chosen todos, or every todo the view matches (`all`). */
export type BulkTarget = {
  readonly todos: readonly Todo[];
  /** The list's marks: the rows these actions change leave it, and come back on Undo, in motion. */
  readonly motion: RowMotion | undefined;
  /** Set once the reader chose every todo the view matches, `total` of them, read from overlordd when the action runs. */
  readonly all: {
    readonly view: View;
    readonly total: number;
    readonly canDispatch: () => boolean;
  } | null;
  /** Ends the selection once an action is sent. */
  readonly clear: () => void;
};

/**
 * The selection bar's actions on the chosen todos: the shared groups (Hand off, Postpone; Done, Cancelled, Stale,
 * Noise), then the Priority and State picks. A todo an action would leave as it is gets no call (`bulkAct`), so no
 * entry is disabled here. With `all`, they act on every todo the view matches.
 */
export function useBulkTodoActions({ todos, all, motion, clear }: BulkTarget): {
  readonly handlers: Handlers;
  readonly setState: (state: TodoStateBody["state"]) => void;
  readonly setLevel: (level: Todo["level"]) => void;
} {
  const { act, project, vocab } = usePanel();
  const count = all === null ? todos.length : all.total;
  const targets = all === null ? todos : () => matchingTodos(project, all.view);
  const run = (a: Act) => {
    if (all !== null && !all.canDispatch()) return;
    act(a);
    clear();
  };
  const setState = (state: TodoStateBody["state"]) =>
    run(
      bulkAct({
        call: { action: "state", state },
        count,
        motion,
        project,
        same: (t) => t.state === state,
        todos: targets,
        verb: stateWord(vocab, "todo", state),
        vocab,
      }),
    );
  const setLevel = (level: Todo["level"]) =>
    run(
      bulkAct({
        call: { action: "level", level },
        count,
        motion,
        project,
        same: (t) => t.level === level,
        todos: targets,
        verb: `set to priority ${levelName(level)}`,
        vocab,
      }),
    );
  const handlers: Handlers = {
    count,
    handOff: {
      run: () =>
        run(
          bulkAct({
            call: { action: "hand-off" },
            count,
            motion,
            project,
            // One already in hand (the main session's or the user's) gets no second hand-off notice.
            same: (t) => t.state === "in_progress",
            todos: targets,
            verb: `sent to the ${word(vocab, "main-session", { sentence: true })}`,
            vocab,
          }),
        ),
      why: null,
    },
    mark: (state) => setState(state),
    markWhy: () => null,
    postpone: ({ window, label }) =>
      run(
        bulkAct({
          call: { action: "postpone", window },
          count,
          motion,
          project,
          // A timed window moves the todo's return time, which is a change; only "forever" twice is not.
          same: (t) =>
            window === "forever" && t.state === "postponed" && t.postponed_until === null,
          todos: targets,
          verb: `postponed ${label === "forever" ? "forever" : `for ${label}`}`,
          vocab,
        }),
      ),
    postponeWhy: () => null,
  };
  return { handlers, setLevel, setState };
}
