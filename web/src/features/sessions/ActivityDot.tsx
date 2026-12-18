import type { Vocab } from "@overlord/api/vocab";
import { type Activity, activityDetail, activityWord } from "@overlord/core/sessions/activity";
import { statusWord } from "@overlord/core/sessions/status";
import type { ComponentProps } from "react";
import { StatusDot } from "@/components/atoms/StatusDot";

/**
 * Each activity's look, told apart by shape as well as colour (a reader may see neither hue nor motion): a soft halo for
 * a session that is active or calls for you (working, asking), a darker rim on the incident's amber so it holds on a
 * light row, a plain dot for idle and stopped, half a dot for starting, a hollow ring for none.
 */
const DOT: Readonly<Record<Activity, ComponentProps<typeof StatusDot>>> = {
  asking: { halo: true, tone: "info" },
  idle: { tone: "muted" },
  incident: { rim: true, tone: "warn" },
  none: { tone: "hollow" },
  starting: { tone: "half" },
  stopped: { tone: "destructive" },
  working: { halo: true, pulse: true, tone: "ok" },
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
    return <StatusDot className={className} tone="none" />;
  }
  const label = `Session: ${activityWord(activity, vocab)}`;
  return (
    <StatusDot
      {...(stuck && (activity === "idle" || activity === "none") ? DOT.incident : DOT[activity])}
      aria-label={label}
      className={className}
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
