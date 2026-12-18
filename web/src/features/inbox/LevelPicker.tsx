import type { Todo } from "@overlord/api/client/types.gen";
import { levelName } from "@overlord/core/inbox/marks";
import { usePickLevel } from "@overlord/core/inbox/pickers";
import { LevelBadge } from "./LevelBadge";
import { Face, LevelOptions, PickerMenu, type Variant } from "./PickerMenu";

/** A todo's priority, changed in place: the Inbox's Priority cell and the side panel's level chip. */
export function LevelPicker({
  todo,
  variant = "cell",
}: {
  readonly todo: Todo;
  readonly variant?: Variant;
}) {
  const pick = usePickLevel(todo);
  return (
    <PickerMenu
      face={
        <Face label={`Priority of ${todo.title}: ${levelName(todo.level)}`} variant={variant}>
          <LevelBadge brief={variant === "cell"} level={todo.level} none="bars" />
        </Face>
      }
      onPick={pick}
      title="Priority"
      value={todo.level}
    >
      <LevelOptions />
    </PickerMenu>
  );
}
