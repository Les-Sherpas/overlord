import type { Vocab } from "@overlord/api/vocab";
import {
  TASK_STATUS_TONE,
  type TaskCondition,
  type TaskStatus,
  type TaskStatusKey,
  taskStatusShort,
  taskStatusWord,
} from "@overlord/core/sessions/taskStatus";
import type { WaitActor } from "@overlord/core/sessions/waitSentence";
import { cn } from "cn";
import {
  ActivityIcon,
  CheckIcon,
  CircleDashedIcon,
  CircleDotIcon,
  CircleIcon,
  CircleXIcon,
  ClockIcon,
  FlagIcon,
  GitMergeIcon,
  GitPullRequestIcon,
  type LucideIcon,
  MessageCircleQuestionIcon,
  MessageSquareIcon,
  OctagonXIcon,
  PauseIcon,
  ShieldAlertIcon,
  UserIcon,
} from "lucide-react";
import { Badge } from "@/components/atoms/Badge";
import { StatusDot } from "@/components/atoms/StatusDot";
import { Tip, Tooltip, TooltipContent, TooltipTrigger } from "@/components/atoms/Tooltip";
import { followInApp, type InAppLink } from "@/lib/links";

const ICONS: Readonly<Record<TaskStatusKey, LucideIcon>> = {
  checks: CircleDotIcon,
  "checks-red": CircleXIcon,
  condition: ClockIcon,
  done: CheckIcon,
  guard: ShieldAlertIcon,
  idle: CircleDashedIcon,
  merge: GitMergeIcon,
  "not-started": CircleIcon,
  parked: PauseIcon,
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

/** Who must act for a wait, by its icon: the owner's person first; the rest by what they are. */
const ACTOR_ICONS: Readonly<Record<WaitActor, LucideIcon>> = {
  other: CircleDashedIcon,
  pr: GitPullRequestIcon,
  session: MessageSquareIcon,
  task: FlagIcon,
  timer: ClockIcon,
  you: UserIcon,
};

/**
 * The wait's sentence beside the chip, in full and wrapped: who acts by its icon, the sentence, and under it why it
 * cannot fire, in the warning tone. Its hint, when there is one, is on hover; a wait behind a task links to it.
 */
export function TaskConditionLine({
  condition,
  ticketLink,
  singleLine = false,
}: {
  readonly condition: TaskCondition;
  readonly ticketLink: (slug: string) => InAppLink;
  /**
   * One line that truncates, for the task cell's state line, whose row must stay one height: the sentence clips (the whole
   * of it, and why it cannot fire, are on hover and in the panel). Off (the default, the panel's own), it wraps in full.
   */
  readonly singleLine?: boolean;
}) {
  const link = condition.ticket === null ? null : ticketLink(condition.ticket);
  const className = cn(
    "flex max-w-full min-w-0 rounded-sm text-xs text-muted-foreground focus-visible:ring-3 focus-visible:ring-ring/50 focus-visible:outline-none",
    singleLine ? "items-center gap-1.5" : "items-start gap-1.5 [overflow-wrap:anywhere]",
  );
  const Icon = ACTOR_ICONS[condition.actor];
  const words = (
    <>
      <Icon
        aria-hidden="true"
        className={cn(
          "size-3.5 shrink-0",
          singleLine ? undefined : "mt-0.5",
          condition.actor === "you" ? "text-foreground" : "text-subtle-foreground",
        )}
      />
      {singleLine ? (
        <span
          className={cn(
            "min-w-0 truncate",
            condition.actor === "you" && "font-medium text-foreground",
          )}
        >
          {condition.text}
        </span>
      ) : (
        <span className="flex min-w-0 flex-col gap-0.5">
          <span className={cn(condition.actor === "you" && "font-medium text-foreground")}>
            {condition.text}
          </span>
          {condition.stuck === null ? null : <span className="text-warn">{condition.stuck}</span>}
        </span>
      )}
    </>
  );
  const line =
    link === null ? (
      <span
        className={className}
        data-slot="task-condition"
        tabIndex={condition.hint === null ? undefined : 0}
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
    return link === null ? <Tip text={condition.text}>{line}</Tip> : line;
  }
  return (
    <Tooltip>
      <TooltipTrigger render={line} />
      <TooltipContent className="max-w-xs">{condition.hint}</TooltipContent>
    </Tooltip>
  );
}
