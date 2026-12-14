import type { LinkChecks, RunState } from "@overlord/api/client/types.gen";
import { useNow } from "@overlord/core/now";
import { ciProgress } from "@overlord/core/sessions/ciProgress";
import { cn } from "cn";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { useReducedMotion } from "@/lib/motion";

/**
 * A segment's fill by its check's state, told apart by more than colour: the count and the list say the same. Passed and
 * failed are the tones they name; a running check is the primary under a sweep; a queued one is an empty rule.
 */
const SEGMENT: Readonly<Record<RunState, string>> = {
  failed: "bg-destructive-core",
  passed: "bg-ok-core",
  queued: "bg-border-strong/60",
  running: "bg-primary/35",
};

/** The list's dot by state, on the tooltip's inverted ground. */
const DOT: Readonly<Record<RunState, string>> = {
  failed: "bg-destructive-core",
  passed: "bg-ok-core",
  queued: "border border-background/40",
  running: "border-[1.5px] border-background",
};

/** How far apart, in ms, each running segment's sweep starts, so several read as one wave. */
const SWEEP_STAGGER_MS = 140;

/**
 * A link's CI as one small element: a segment per gating check, the count finished of all, the elapsed time of the longest
 * running check and the time left when earlier runs tell it (`ciProgress`). While checks run, the running segments
 * sweep; on a failure or once all passed it settles, static, red or green. Hover or focus lists every check with its
 * state and duration, `reason` (why the ticket waits) first when given. `still` draws it without movement whatever the
 * reader's motion setting; a reader who asked for less motion gets that by default, with the same information.
 */
export function CiProgress({
  checks,
  reason = null,
  still = false,
}: {
  readonly checks: LinkChecks;
  readonly reason?: string | null;
  readonly still?: boolean;
}) {
  const now = useNow();
  const reduced = useReducedMotion();
  const view = ciProgress(checks, now);
  if (view === null) {
    return null;
  }
  const moving = view.verdict === "running" && !still && !reduced;
  const firstRunning = view.segments.indexOf("running");
  return (
    <Tooltip>
      <TooltipTrigger
        render={
          <button
            aria-label={reason === null ? view.summary : `${reason} · ${view.summary}`}
            className="inline-flex max-w-full min-w-0 cursor-default items-center gap-1.5 rounded-sm text-xs tabular-nums focus-visible:ring-3 focus-visible:ring-ring/50 focus-visible:outline-none"
            data-slot="ci-progress"
            data-verdict={view.verdict}
            type="button"
          >
            <span aria-hidden="true" className="flex h-1.5 w-20 shrink-0 gap-px">
              {view.segments.map((state, i) => {
                const sweep = moving && state === "running";
                const delay = (i - firstRunning) * SWEEP_STAGGER_MS;
                return (
                  <span
                    className={cn(
                      "relative min-w-px flex-1 overflow-hidden rounded-[1px]",
                      state === "running" && !moving ? "bg-primary/70" : SEGMENT[state],
                    )}
                    data-state={state}
                    // biome-ignore lint/suspicious/noArrayIndexKey: segments are positions, redrawn whole
                    key={i}
                  >
                    {sweep ? (
                      <span
                        className="absolute inset-y-0 left-0 w-1/2 animate-progress-slide bg-primary motion-reduce:animate-none"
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
              <span className="shrink-0 text-destructive">{view.failed} failed</span>
            ) : null}
            {view.elapsed === null ? null : (
              <span className="shrink-0 text-muted-foreground">{view.elapsed}</span>
            )}
            {view.verdict === "running" && view.elapsed === null ? (
              <span className="shrink-0 text-muted-foreground">queued</span>
            ) : null}
            {view.left === null ? null : (
              <span className="min-w-0 truncate text-muted-foreground">{view.left}</span>
            )}
          </button>
        }
      />
      <TooltipContent className="flex-col items-stretch gap-1">
        {reason === null ? null : <span className="font-medium">{reason}</span>}
        <span>{view.summary}</span>
        <ul className="flex flex-col gap-0.5 tabular-nums">
          {view.lines.map((line) => (
            <li className="flex items-center gap-1.5" key={line.name}>
              <span
                aria-hidden="true"
                className={cn("size-1.5 shrink-0 rounded-full", DOT[line.state])}
              />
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
