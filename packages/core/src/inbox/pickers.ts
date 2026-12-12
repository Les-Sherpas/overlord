import type { Todo } from "@overlord/api/client/types.gen";
import { useTodoPatcher } from "@overlord/api/inbox/todoCache";
import { usePanel } from "../panel/context";
import { LEVELS } from "./filters";
import {
  CLOSING,
  type Closing,
  closeTodo,
  levelTodo,
  OPEN_MARKS,
  type OpenMark,
  openTodo,
  type RowHooks,
} from "./marks";

/** The priority a menu value names; undefined for any other value. */
export function levelOf(value: string): Todo["level"] | undefined {
  return LEVELS.find((level) => level === value);
}

/** The state a menu value names, open or closing; undefined for any other value, such as one the menu only shows. */
export function stateOf(value: string): OpenMark | Closing | undefined {
  return OPEN_MARKS.find((s) => s === value) ?? CLOSING.find((s) => s === value);
}

/** A todo's priority pick, saved at once (drawn before overlordd answers, put back on a refusal) with Undo in its toast. */
export function usePickLevel(todo: Todo): (value: string) => void {
  const { act, project } = usePanel();
  const patch = useTodoPatcher(project);
  return (value) => {
    const level = levelOf(value);
    if (level !== undefined) {
      act(levelTodo(todo, level, project, patch));
    }
  };
}

/**
 * A todo's state pick: an open state is drawn at once; a closing one is the `⋯` menu's own mark, the row leaving the
 * list (`onLeave`).
 */
export function usePickState(todo: Todo, { onLeave, onStay }: RowHooks): (value: string) => void {
  const { act, project, vocab } = usePanel();
  const patch = useTodoPatcher(project);
  const row = { onLeave, onStay, project, vocab };
  return (value) => {
    const open = OPEN_MARKS.find((s) => s === value);
    const closing = CLOSING.find((s) => s === value);
    if (open !== undefined) {
      act(openTodo(todo, open, { ...row, patch }));
    } else if (closing !== undefined) {
      act(closeTodo(todo, closing, row));
    }
  };
}
