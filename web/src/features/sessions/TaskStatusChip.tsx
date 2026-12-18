import type { Vocab } from "@overlord/api/vocab";
import {
  TASK_STATUS_TONE,
  type TaskCondition,
  type TaskStatus,
  type TaskStatusKey,
  taskStatusShort,
  taskStatusWord,
} from "@overlord/core/sessions/taskStatus";
import { cn } from "cn";
import {
  ActivityIcon,
  CheckIcon,
  CircleDashedIcon,
  CircleDotIcon,
  CircleIcon,
  CircleXIcon,
  ClockIcon,
  EyeIcon,
  FlagIcon,
  GitMergeIcon,
  type LucideIcon,
  MessageCircleQuestionIcon,
  OctagonXIcon,
  PauseIcon,
  PencilLineIcon,
  ShieldAlertIcon,
} from "lucide-react";
import { Badge } from "@/components/atoms/Badge";
import { StatusDot } from "@/components/atoms/StatusDot";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/atoms/Tooltip";
import { followInApp, type InAppLink } from "@/lib/links";

const ICONS: Readonly<Record<TaskStatusKey, LucideIcon>> = {
  changes: PencilLineIcon,
  checks: CircleDotIcon,
  "checks-red": CircleXIcon,
  condition: ClockIcon,
  done: CheckIcon,
  guard: ShieldAlertIcon,
  idle: CircleDashedIcon,
  merge: GitMergeIcon,
  "not-started": CircleIcon,
  parked: PauseIcon,
  review: EyeIcon,
  stuck: OctagonXIcon,
  task: FlagIcon,
  working: ActivityIcon,
  you: MessageCircleQuestionIcon,
};

/**
 * The status as a chip: its tone, its icon and its short word; on hover and to a screen reader the status in full, then
 * overlordd's sentence for the wait.
 */
export function TaskStatusChip({
  status,
  vocab,
}: {
  readonly status: TaskStatus;
  readonly vocab: Vocab;
}) {
  const Icon = ICONS[status.key];
  const full = taskStatusWord(status.key, vocab);
  const chip = (
    <Badge
      aria-label={full}
      className="max-w-full"
      data-slot="task-status"
      data-status={status.key}
      tabIndex={0}
      variant={TASK_STATUS_TONE[status.key]}
    >
      {status.key === "working" ? (
        <span aria-hidden="true" className="relative inline-flex size-1.5">
          <span className="absolute inset-0 animate-ping rounded-full bg-ok-core opacity-70 motion-reduce:hidden" />
          <StatusDot className="relative" size="sm" tone="ok" />
        </span>
      ) : (
        <Icon aria-hidden="true" />
      )}
      <span aria-hidden="true" className="truncate">
        {taskStatusShort(status.key, vocab)}
      </span>
    </Badge>
  );
  return (
    <Tooltip>
      <TooltipTrigger render={chip} />
      <TooltipContent className="flex max-w-xs flex-col gap-0.5">
        <span className="font-medium">{full}</span>
        {status.detail === null ? null : <span>{status.detail}</span>}
      </TooltipContent>
    </Tooltip>
  );
}

/**
 * What ends the wait, beside the chip: "until #306 merges", a probe's script by name with its description on hover, the
 * ticket it waits behind as a link.
 */
export function TaskConditionLine({
  condition,
  ticketLink,
}: {
  readonly condition: TaskCondition;
  readonly ticketLink: (slug: string) => InAppLink;
}) {
  const link = condition.ticket === null ? null : ticketLink(condition.ticket);
  const className =
    "line-clamp-2 max-w-full min-w-0 rounded-sm text-xs text-muted-foreground [overflow-wrap:anywhere] focus-visible:ring-3 focus-visible:ring-ring/50 focus-visible:outline-none";
  const words = (
    <>
      <span className="text-subtle-foreground">until </span>
      {condition.text}
    </>
  );
  const line =
    link === null ? (
      <span
        className={className}
        data-slot="task-condition"
        tabIndex={condition.hint === null ? undefined : 0}
        title={condition.hint === null ? condition.text : undefined}
      >
        {words}
      </span>
    ) : (
      <a
        className={cn(className, "text-primary underline-offset-2 hover:underline")}
        data-slot="task-condition"
        href={link.href}
        onClick={(event) => followInApp(event, link.follow)}
      >
        {words}
      </a>
    );
  if (condition.hint === null) {
    return line;
  }
  return (
    <Tooltip>
      <TooltipTrigger render={line} />
      <TooltipContent className="max-w-xs">{condition.hint}</TooltipContent>
    </Tooltip>
  );
}
