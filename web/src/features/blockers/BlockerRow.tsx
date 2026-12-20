import type { BlockerJson } from "@overlord/api/client/types.gen";
import {
  byHandLabel,
  clearsLabel,
  kindLabel,
  toneOf,
  willNotFireLabel,
} from "@overlord/core/blockers/blockers";
import { usePanel } from "@overlord/core/panel/context";
import { cn } from "cn";
import {
  GitPullRequestIcon,
  HandIcon,
  HourglassIcon,
  type LucideIcon,
  TicketIcon,
  TimerIcon,
} from "lucide-react";
import { Age } from "@/components/atoms/Age";
import { Badge } from "@/components/atoms/Badge";
import { ErrorLine } from "@/components/atoms/ErrorLine";
import { useHeldFailure } from "@/features/readers/heldAnswers";
import { ClearsWhen } from "./ClearsWhen";

const CLEARS_ICONS: Readonly<Record<string, LucideIcon>> = {
  checks: GitPullRequestIcon,
  hand: HandIcon,
  merged: GitPullRequestIcon,
  "outside-pr": GitPullRequestIcon,
  task: TicketIcon,
  time: TimerIcon,
  "trunk-checks": GitPullRequestIcon,
  window: TimerIcon,
};

/** The icon before a card's "clears when": its kind of condition, an hourglass for any other. */
export function clearsIcon(blocker: Pick<BlockerJson, "clears">): LucideIcon {
  return CLEARS_ICONS[blocker.clears.kind] ?? HourglassIcon;
}

/** The kind chip's variant for each tone of a card. */
export const CHIP_VARIANT = { danger: "destructive", info: "info", warn: "warn" } as const;

/** Whether a probe the card waits on cannot run: its script is broken, or its review rejected it. */
export function probeCannotRun(blocker: Pick<BlockerJson, "probe">): boolean {
  return blocker.probe?.broken === true || blocker.probe?.review === "rejected";
}

/**
 * The colour of the line down a row's left edge: red for a broken card, amber for one whose probe cannot run or whose
 * condition cannot fire now.
 */
function barOf(blocker: BlockerJson): "bg-destructive-core" | "bg-warn-core" | null {
  if (toneOf(blocker) === "danger") {
    return "bg-destructive-core";
  }
  return probeCannotRun(blocker) || blocker.will_not_fire !== null ? "bg-warn-core" : null;
}

/**
 * The content of one Blockers entry in the dock's list, inside the row `ReaderPush` draws (its button, cursor and
 * chevron): the kind chip in its tone, the holder (the task), the age; the card's sentence cut at two lines; the ID and
 * what clears the card on one line, cut with an ellipsis. Everything else (the detail, the probe, the rule, the ladder's
 * rung) is in the reader. A broken card draws the red line, one a probe cannot run the amber; one whose condition
 * cannot fire now draws the amber and says why under its ID ("will not fire: Bob is idle"); a failed clear says so.
 */
export function BlockerRow({
  blocker,
  now,
}: {
  readonly blocker: BlockerJson;
  readonly now: number;
}) {
  const { vocab } = usePanel();
  const bar = barOf(blocker);
  const failure = useHeldFailure("blockers", blocker.id);
  const stuck = willNotFireLabel(blocker);
  return (
    <div
      className="flex min-w-0 flex-1 gap-2.5 text-left"
      data-bar={bar === null ? undefined : bar === "bg-warn-core" ? "warn" : "danger"}
    >
      <span
        aria-hidden="true"
        className={cn("w-1 shrink-0 self-stretch rounded-full", bar ?? "bg-transparent")}
      />
      <div className="flex min-w-0 flex-1 flex-col gap-1">
        <div className="flex items-center gap-2 text-xs text-muted-foreground">
          <Badge variant={CHIP_VARIANT[toneOf(blocker)]}>{kindLabel(blocker)}</Badge>
          <span className="min-w-0 truncate font-medium text-foreground">{blocker.slug}</span>
          <Age at={blocker.raised} className="ml-auto" now={now} verb="since" />
        </div>
        <p className="line-clamp-2 text-pretty break-words text-sm text-foreground">
          {blocker.prose}
        </p>
        <div className="flex min-w-0 items-center gap-2">
          <span className="shrink-0 font-mono text-xs font-semibold text-foreground">
            {blocker.id}
          </span>
          <ClearsWhen
            byHand={byHandLabel(blocker.clears)}
            icon={clearsIcon(blocker)}
            label={clearsLabel(blocker.clears, vocab)}
          />
        </div>
        {stuck === null ? null : (
          <p className="text-pretty text-xs font-medium text-warn" data-slot="will-not-fire">
            {stuck.charAt(0).toUpperCase()}
            {stuck.slice(1)}
          </p>
        )}
        {failure === null ? null : (
          <ErrorLine className="text-pretty" size="xs">
            {failure}
          </ErrorLine>
        )}
      </div>
    </div>
  );
}
