import type { Todo } from "@overlord/api/client/types.gen";
import type { RowHooks } from "@overlord/core/inbox/marks";
import { usePickState } from "@overlord/core/inbox/pickers";
import { usePanel } from "@overlord/core/panel/context";
import { stateWord } from "@overlord/core/vocab";
import { Face, PickerMenu, StateOptions, type Variant } from "./PickerMenu";
import { TodoStateBadge } from "./TodoStateBadge";

/**
 * A todo's state, changed in place: the Inbox's State cell and the side panel's state chip. A closing pick (done,
 * cancelled, stale, noise) is the `⋯` menu's own mark: the row leaves the list at once (`onLeave`). What a state sets
 * off besides (Investigate's ticket, a commitment's reply) stays with the `⋯` menu and the panel's
 * buttons: here a state is only a state.
 */
export function StatePicker({
  todo,
  variant = "cell",
  onLeave,
  onStay,
}: RowHooks & {
  readonly todo: Todo;
  readonly variant?: Variant;
}) {
  const { vocab } = usePanel();
  const pick = usePickState(todo, { onLeave, onStay });
  return (
    <PickerMenu
      face={
        <Face
          label={`State of ${todo.title}: ${stateWord(vocab, "todo", todo.state)}`}
          variant={variant}
        >
          <TodoStateBadge state={todo.state} vocab={vocab} />
        </Face>
      }
      onPick={pick}
      title="State"
      value={todo.state}
    >
      <StateOptions current={todo.state} vocab={vocab} />
    </PickerMenu>
  );
}
