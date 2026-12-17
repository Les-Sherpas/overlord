import type { Vocab } from "@overlord/api/vocab";
import { type Activity, activityDetail, activityWord } from "@overlord/core/sessions/activity";
import { statusWord } from "@overlord/core/sessions/status";
import { cn } from "cn";
import { sessionsText } from "./sessions.i18n";

/**
 * Each activity's look, told apart by shape as well as colour (a reader may see neither hue nor motion): a soft halo for
 * a session that is active or calls for you (working, asking), a darker rim on the incident's amber so it holds on a
 * light row, a plain dot for idle and stopped, half a dot for starting, a hollow ring for none.
 */
const DOT: Readonly<Record<Activity, string>> = {
  asking: "bg-info-core ring-[3px] ring-info-core/30",
  idle: "bg-subtle-foreground",
  incident: "border border-warn bg-warn-core",
  none: "border border-subtle-foreground",
  starting:
    "border border-subtle-foreground bg-[linear-gradient(to_right,var(--subtle-foreground)_50%,transparent_50%)]",
  stopped: "bg-destructive-core",
  working: "bg-ok-core ring-[3px] ring-ok-core/30 animate-pulse motion-reduce:animate-none",
};

/**
 * The activity as a small coloured circle, named to a screen reader and on hover ("Session: Working · in a turn"),
 * pulsing while the session is in a turn (still for a reader who asked for less motion; its halo stays). A closed
 * ticket's slot is empty but keeps the dot's width, so the titles beside it stay aligned. `incident` is the open
 * incident's error.
 */
export function ActivityDot({
  activity,
  vocab,
  incident = null,
  stuck = false,
  className,
}: {
  readonly activity: Activity | null;
  readonly vocab: Vocab;
  readonly incident?: string | null;
  /** The ticket is stuck (its row is a warn row): an idle or empty dot takes the warn rim, so the row says one thing. */
  readonly stuck?: boolean;
  readonly className?: string;
}) {
  if (activity === null) {
    return <span aria-hidden="true" className={cn("inline-flex size-2 shrink-0", className)} />;
  }
  const label = sessionsText("session", { activity: activityWord(activity, vocab) });
  return (
    <span
      aria-label={label}
      className={cn(
        "inline-flex size-2 shrink-0 rounded-full",
        stuck && (activity === "idle" || activity === "none") ? DOT.incident : DOT[activity],
        className,
      )}
      role="img"
      title={`${label} · ${activityDetail(activity, vocab, incident)}`}
    />
  );
}

/**
 * The activity as its dot and its word, for a fact line (the ticket's panel head). A closed ticket has no activity: its
 * word is the ticket's own ("Done"), with no dot.
 */
export function ActivityLabel({
  activity,
  vocab,
  incident = null,
}: {
  readonly activity: Activity | null;
  readonly vocab: Vocab;
  readonly incident?: string | null;
}) {
  if (activity === null) {
    return <span className="text-xs">{statusWord("done", vocab)}</span>;
  }
  return (
    <span className="inline-flex items-center gap-1.5 text-xs">
      <ActivityDot activity={activity} incident={incident} vocab={vocab} />
      <span aria-hidden="true">{activityWord(activity, vocab)}</span>
    </span>
  );
}
