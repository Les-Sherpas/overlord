import type { LinkChecks, RunState } from "@overlord/api/client/types.gen";
import { useNow } from "@overlord/core/now";
import { ciProgress } from "@overlord/core/sessions/ciProgress";
import { cn } from "cn";
import { Badge } from "@/components/atoms/Badge";
import { Button } from "@/components/atoms/Button";
import { StatusDot } from "@/components/atoms/StatusDot";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/atoms/Tooltip";
import { useReducedMotion } from "@/lib/motion";

/**
 * A segment's fill by its check's state, told apart by more than colour: the count and the list say the same. Passed and
 * failed are the tones they name; a running check is its kind's tone under a sweep (`KIND`); a queued one is an empty
 * rule.
 */
const SEGMENT: Readonly<Record<Exclude<RunState, "running">, string>> = {
  failed: "bg-destructive-core",
  passed: "bg-ok-core",
  queued: "bg-border-strong/60",
};

/** The list's dot by state, on the tooltip's inverted ground. */
const DOT: Readonly<
  Record<RunState, { readonly tone: "destructive" | "ok" | "hollow"; readonly className?: string }>
> = {
  failed: { tone: "destructive" },
  passed: { tone: "ok" },
  queued: { className: "border-background/40", tone: "hollow" },
  running: { className: "border-[1.5px] border-background", tone: "hollow" },
};

/**
 * Which CI a bar shows: the pull request's head (`branch`), the push pipeline of its merge commit on the trunk (`main`),
 * or écluse's build of its merge-queue candidate (`queue`).
 */
export type CiKind = "branch" | "main" | "queue";

/**
 * Each kind's label chip and running tone: branch keeps the primary sweep under an info chip, main CI the accent, the
 * queue build purple. Passed and failed segments keep the tones they name whatever the kind.
 */
const KIND: Readonly<
  Record<
    CiKind,
    {
      readonly label: string;
      readonly badge: "info" | "accent" | "purple";
      readonly running: string;
      readonly runningStill: string;
      readonly sweep: string;
    }
  >
> = {
  branch: {
    badge: "info",
    label: "branch CI",
    running: "bg-primary/35",
    runningStill: "bg-primary/70",
    sweep: "bg-primary",
  },
  main: {
    badge: "accent",
    label: "main CI",
    running: "bg-accent-foreground/35",
    runningStill: "bg-accent-foreground/70",
    sweep: "bg-accent-foreground",
  },
  queue: {
    badge: "purple",
    label: "queue build",
    running: "bg-purple/35",
    runningStill: "bg-purple/70",
    sweep: "bg-purple",
  },
};

/** How far apart, in ms, each running segment's sweep starts, so several read as one wave. */
const SWEEP_STAGGER_MS = 140;

/**
 * A link's CI as one small element: a segment per gating check, the count finished of all, the elapsed time of the longest
 * running check and the time left when earlier runs tell it (`ciProgress`). While checks run, the running segments
 * sweep; on a failure or once all passed it settles, static, red or green. Hover or focus lists every check with its
 * state and duration, `reason` (why the ticket waits) first when given. `still` draws it without movement whatever the
 * reader's motion setting; a reader who asked for less motion gets that by default, with the same information.
 * `compact` (the task cell's checks line): one line, a shorter meter, the time left when known else the time elapsed, never both,
 * and a failure as the failing check's name; the tooltip keeps everything. `kind` puts its label chip ahead of the bar
 * and tints the running segments (`KIND`), so a branch's CI never reads as the trunk's.
 */
export function CiProgress({
  checks,
  kind,
  reason = null,
  still = false,
  compact = false,
  narrow = false,
}: {
  readonly checks: LinkChecks;
  readonly kind: CiKind;
  readonly reason?: string | null;
  readonly still?: boolean;
  readonly compact?: boolean;
  /** A narrow meter beside a graph node; preserves the count and scoped time. */
  readonly narrow?: boolean;
}) {
  const now = useNow();
  const reduced = useReducedMotion();
  const view = ciProgress(checks, now);
  if (view === null) {
    return null;
  }
  const moving = view.verdict === "running" && !still && !reduced;
  const firstRunning = view.segments.indexOf("running");
  const failedName = view.lines.find((line) => line.state === "failed")?.name;
  const failedWords =
    compact && view.failed === 1 && failedName !== undefined
      ? `${failedName} failed`
      : `${view.failed} failed`;
  const time = compact ? (view.left ?? view.elapsed) : view.elapsed;
  const tone = KIND[kind];
  const label = [reason, tone.label, view.summary].filter((part) => part !== null).join(" · ");
  return (
    <Tooltip>
      <TooltipTrigger
        render={
          <Button
            aria-label={label}
            className="inline-flex max-w-full min-w-0 cursor-default items-center gap-x-1.5 rounded-sm text-xs tabular-nums"
            data-kind={kind}
            data-slot="ci-progress"
            data-verdict={view.verdict}
            variant="bare"
          >
            <Badge aria-hidden="true" data-slot="ci-kind" variant={tone.badge}>
              {narrow && kind !== "queue" ? (kind === "branch" ? "Branch" : "Main") : tone.label}
            </Badge>
            <span
              aria-hidden="true"
              className={cn(
                "flex h-1.5 shrink-0 gap-px",
                narrow ? "w-9" : compact ? "w-14" : "w-20",
              )}
            >
              {view.segments.map((state, i) => {
                const sweep = moving && state === "running";
                const delay = (i - firstRunning) * SWEEP_STAGGER_MS;
                return (
                  <span
                    className={cn(
                      "relative min-w-px flex-1 overflow-hidden rounded-[1px]",
                      state === "running"
                        ? moving
                          ? tone.running
                          : tone.runningStill
                        : SEGMENT[state],
                    )}
                    data-state={state}
                    // biome-ignore lint/suspicious/noArrayIndexKey: segments are positions, redrawn whole
                    key={i}
                  >
                    {sweep ? (
                      <span
                        className={cn(
                          "absolute inset-y-0 left-0 w-1/2 animate-progress-slide motion-reduce:animate-none",
                          tone.sweep,
                        )}
                        style={{ animationDelay: `${delay}ms` }}
                      />
                    ) : null}
                  </span>
                );
              })}
            </span>
            <span className="shrink-0 text-foreground">{view.count}</span>
            {view.verdict === "passed" ? <span className="shrink-0 text-ok">passed</span> : null}
            {view.verdict === "failed" ? (
              <span className={cn("text-destructive", compact ? "min-w-0 truncate" : "shrink-0")}>
                {failedWords}
              </span>
            ) : null}
            {time === null ? null : (
              <span
                className={cn(
                  "text-muted-foreground",
                  compact && !narrow ? "min-w-0 truncate" : "shrink-0 whitespace-nowrap",
                )}
              >
                {time}
              </span>
            )}
            {view.verdict === "running" && view.elapsed === null ? (
              <span className="shrink-0 text-muted-foreground">queued</span>
            ) : null}
            {compact || view.left === null ? null : (
              <span className="min-w-0 truncate text-muted-foreground">{view.left}</span>
            )}
          </Button>
        }
      />
      <TooltipContent className="flex-col items-stretch gap-1">
        {reason === null ? null : <span className="font-medium">{reason}</span>}
        <span className="font-medium">{tone.label}</span>
        <span>{view.summary}</span>
        <ul className="flex flex-col gap-0.5 tabular-nums">
          {view.lines.map((line) => (
            <li className="flex items-center gap-1.5" key={line.name}>
              <StatusDot size="sm" {...DOT[line.state]} />
              <span className="min-w-0 truncate font-mono">{line.name}</span>
              <span className="ml-auto shrink-0 pl-2 opacity-80">
                {[line.words, line.duration, line.usual].filter((p) => p !== null).join(" · ")}
              </span>
            </li>
          ))}
        </ul>
      </TooltipContent>
    </Tooltip>
  );
}
