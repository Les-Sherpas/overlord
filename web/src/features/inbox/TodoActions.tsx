/**
 * One todo's actions (`actionGroups`), wherever a todo is drawn: the Messages page's rows (a `⋯` menu) and its side panel (the
 * groups as buttons). A closing action or a postpone moves the todo off the list
 * at once (`onLeave`), a refusal or an Undo brings it back (`onStay`); its toast offers Undo for a few seconds.
 */

import type { TodoListed } from "@overlord/api/client/types.gen";
import type { Opening } from "@overlord/core/inbox/followups";
import type { RowHooks } from "@overlord/core/inbox/marks";
import { useTodoActions } from "@overlord/core/inbox/useTodoActions";
import { usePanel } from "@overlord/core/panel/context";
import { word } from "@overlord/core/vocab";
import { EllipsisIcon } from "lucide-react";
import { type ReactNode, useState } from "react";
import { Button } from "@/components/atoms/Button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuTrigger,
} from "@/components/atoms/DropdownMenu";
import { ActionGroups, ActionMenuItems } from "./ActionGroups";
import { FollowupDialog } from "./FollowupDialog";
import { FollowupMenuItems } from "./FollowupMenuItems";

/**
 * - `row`: the Inbox table's and the Brief's, one always-drawn `⋯` button at the row's end opening the actions menu,
 *   the todo's follow-ups first (`FollowupMenuItems`), each opening its dialog.
 * - `panel`: the side panel's, the same groups as labelled buttons, one under the other, Hand off the main action; `actions` and
 *   `marks` add the panel's own buttons to each group.
 */
export function TodoActions({
  todo,
  variant,
  onLeave,
  onStay,
  actions,
  marks,
}: RowHooks & {
  readonly todo: TodoListed;
  readonly variant: "row" | "panel";
  readonly actions?: ReactNode;
  readonly marks?: ReactNode;
}) {
  const { vocab } = usePanel();
  const [opening, setOpening] = useState<Opening | null>(null);
  const handlers = useTodoActions(todo, { onLeave, onStay });

  if (variant === "panel") {
    return (
      <section aria-label={`${word(vocab, "todo", { sentence: true })} actions`}>
        <ActionGroups actions={actions} handlers={handlers} marks={marks} primary stacked />
      </section>
    );
  }

  return (
    <>
      <DropdownMenu>
        <DropdownMenuTrigger
          render={
            <Button
              aria-label={`Actions for ${todo.title}`}
              className="text-muted-foreground hover:text-foreground pointer-coarse:size-11"
              // The row opens its todo on a click: the menu's button keeps its own.
              onClick={(event) => event.stopPropagation()}
              size="dense"
              iconOnly
              variant="ghost"
            >
              <EllipsisIcon aria-hidden="true" />
            </Button>
          }
        />
        <DropdownMenuContent align="end" className="min-w-48">
          <FollowupMenuItems onOpen={setOpening} todo={todo} />
          <ActionMenuItems handlers={handlers} />
        </DropdownMenuContent>
      </DropdownMenu>
      {opening === null ? null : (
        <FollowupDialog
          onClose={() => setOpening((current) => (current === opening ? null : current))}
          opening={opening}
          todo={todo}
        />
      )}
    </>
  );
}
