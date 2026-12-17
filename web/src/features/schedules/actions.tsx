import type { UserSchedule } from "@overlord/api/client/types.gen";
import { useScheduleWrites } from "@overlord/api/schedules";
import { usePanel } from "@overlord/core/panel/context";
import { EllipsisIcon } from "lucide-react";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuGroup,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { scheduleActionsText } from "./actions.i18n";

/** The user's verbs on one of their schedules, each through the panel's actions (its notice, its refusal) or prompt. */
export type ScheduleActions = {
  /** Fires it now; null while it is not on (overlordd runs only an enabled schedule). */
  readonly runNow: (() => void) | null;
  /** Pause, Resume, or Enable for an agent's proposal: what flips it, and its word. */
  readonly toggle: { readonly word: string; readonly run: () => void };
  /** Asks first, then deletes it. */
  readonly remove: () => void;
};

/** `schedule`'s verbs in `project`: Run now, Pause/Resume (Enable for a proposal), Delete after a confirmation. */
export function useScheduleActions(schedule: UserSchedule): ScheduleActions {
  const { act, prompt, project } = usePanel();
  const writes = useScheduleWrites(project);
  const { name, title } = schedule;
  const proposal = schedule.proposed_by !== null;
  const on = schedule.enabled && !proposal;
  return {
    remove: () =>
      prompt({
        act: () => ({
          failed: scheduleActionsText("deleteFailed", { title }),
          label: scheduleActionsText("deleted", { title }),
          run: () => writes.remove(name),
        }),
        confirm: scheduleActionsText("delete"),
        description: scheduleActionsText("deleteDescription"),
        fields: [],
        title: scheduleActionsText("deleteTitle", { title }),
      }),
    runNow: on
      ? () =>
          act({
            failed: scheduleActionsText("runFailed", { title }),
            label: scheduleActionsText("queued", { title }),
            pending: scheduleActionsText("queuing", { title }),
            run: () => writes.runNow(name),
          })
      : null,
    toggle: on
      ? {
          run: () =>
            act({
              failed: scheduleActionsText("pauseFailed", { title }),
              label: scheduleActionsText("paused", { title }),
              run: () => writes.pause(name),
            }),
          word: scheduleActionsText("pause"),
        }
      : {
          run: () =>
            act({
              failed: scheduleActionsText(proposal ? "enableFailed" : "resumeFailed", { title }),
              label: scheduleActionsText(proposal ? "enabled" : "resumed", { title }),
              run: () => writes.resume(name),
            }),
          word: scheduleActionsText(proposal ? "enable" : "resume"),
        },
  };
}

/** A user schedule's row menu: Run now, Pause/Resume (Enable for a proposal), Edit, then Delete apart. */
export function ScheduleMenu({
  schedule,
  onEdit,
}: {
  readonly schedule: UserSchedule;
  readonly onEdit: () => void;
}) {
  const actions = useScheduleActions(schedule);
  return (
    <DropdownMenu>
      <DropdownMenuTrigger
        render={
          <Button
            aria-label={scheduleActionsText("actionsFor", { title: schedule.title })}
            className="pointer-coarse:size-11"
            size="icon"
            variant="ghost"
          >
            <EllipsisIcon />
          </Button>
        }
      />
      <DropdownMenuContent align="end" className="min-w-48">
        <DropdownMenuGroup>
          <DropdownMenuLabel className="max-w-64 truncate">{schedule.title}</DropdownMenuLabel>
          <DropdownMenuItem disabled={actions.runNow === null} onClick={() => actions.runNow?.()}>
            {scheduleActionsText("runNow")}
          </DropdownMenuItem>
          <DropdownMenuItem onClick={actions.toggle.run}>{actions.toggle.word}</DropdownMenuItem>
          <DropdownMenuItem onClick={onEdit}>{scheduleActionsText("edit")}</DropdownMenuItem>
        </DropdownMenuGroup>
        <DropdownMenuSeparator />
        <DropdownMenuItem onClick={actions.remove} variant="destructive">
          {scheduleActionsText("deleteMenu")}
        </DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
