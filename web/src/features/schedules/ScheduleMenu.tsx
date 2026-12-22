import type { UserSchedule } from "@overlord/api/client/types.gen";
import { type ScheduleAcknowledgement, useScheduleWrites } from "@overlord/api/schedules";
import { usePanel } from "@overlord/core/panel/context";
import { EllipsisIcon } from "lucide-react";
import { Button } from "@/components/atoms/Button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuGroup,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/atoms/DropdownMenu";

/** The user's verbs on one of their schedules, each through the panel's actions (its notice, its refusal) or prompt. */
export type ScheduleActions = {
  /** Fires it now; null while it is not on (overlordd runs only an enabled schedule). */
  readonly runNow: (() => void) | null;
  /** Pause, Resume, or Enable for an agent's proposal: what flips it, and its word. */
  readonly toggle: { readonly word: "Pause" | "Resume" | "Enable"; readonly run: () => void };
  /** Asks first, then deletes it. */
  readonly remove: () => void;
};

/** `schedule`'s verbs in `project`: Run now, Pause/Resume (Enable for a proposal), Delete after a confirmation. */
export function useScheduleActions(
  schedule: UserSchedule,
  onDeleted?: () => void,
  onToggled?: ScheduleAcknowledgement,
): ScheduleActions {
  const { act, prompt, project } = usePanel();
  const writes = useScheduleWrites(project, onToggled);
  const { name, title } = schedule;
  const proposal = schedule.proposed_by !== null;
  const on = schedule.enabled && !proposal;
  return {
    remove: () =>
      prompt({
        act: () => ({
          failed: `delete ${title}`,
          label: `Deleted ${title}`,
          run: () => writes.remove(name, onDeleted),
        }),
        confirm: "Delete",
        description:
          "It stops running and its run history goes. Work it already started stays. This cannot be undone.",
        fields: [],
        title: `Delete the schedule ${title}?`,
      }),
    runNow: on
      ? () =>
          act({
            failed: `run ${title}`,
            label: `Queued a run of ${title}`,
            pending: `Queuing a run of ${title}…`,
            run: () => writes.runNow(name),
          })
      : null,
    toggle: on
      ? {
          run: () =>
            act({
              failed: `pause ${title}`,
              label: `Paused ${title}`,
              run: writes.toggle(name, false),
            }),
          word: "Pause",
        }
      : {
          run: () =>
            act({
              failed: `${proposal ? "enable" : "resume"} ${title}`,
              label: `${proposal ? "Enabled" : "Resumed"} ${title}`,
              run: writes.toggle(name, true),
            }),
          word: proposal ? "Enable" : "Resume",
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
            aria-label={`Actions for ${schedule.title}`}
            className="pointer-coarse:size-11"
            size="control"
            iconOnly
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
            Run now
          </DropdownMenuItem>
          <DropdownMenuItem onClick={actions.toggle.run}>{actions.toggle.word}</DropdownMenuItem>
          <DropdownMenuItem onClick={onEdit}>Edit…</DropdownMenuItem>
        </DropdownMenuGroup>
        <DropdownMenuSeparator />
        <DropdownMenuItem onClick={actions.remove} variant="destructive">
          Delete…
        </DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
