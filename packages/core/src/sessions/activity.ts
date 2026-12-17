/**
 * What the omp session on a ticket is doing now, as the session host reports it (`session_host::status_word`: `working`,
 * `idle`, `blocked` while it holds a form; none before its first `get_state` answered), with the supervisor's open
 * provider incidents and a home the host no longer knows on top. The Tasks table draws it as a dot before the title;
 * the ticket's panel as the dot and its word. It is the session's activity, never the ticket's progress: the watcher's
 * tag (the Status column) says that.
 */

import type { TableTicket } from "@overlord/api/client/types.gen";
import type { Vocab } from "@overlord/api/vocab";
import { capitalise } from "../text";
import { stateWord, word } from "../vocab";
import { activityText } from "./activity.i18n";
import { isOpen, type TicketFacts } from "./status";

/** Every activity, in the order the table ranks them: what needs the eye first. */
export const ACTIVITIES = [
  "stopped",
  "incident",
  "asking",
  "working",
  "starting",
  "idle",
  "none",
] as const;
export type Activity = (typeof ACTIVITIES)[number];

/**
 * A ticket's activity: none for a closed ticket (its session moved on or ended, so no colour is the ticket's any more);
 * `none` while no session is on it (unassigned, or queued behind its session's current ticket); then `stopped` when the
 * host knows no home for its session, `incident` while the supervisor holds an open provider incident on it, else the
 * host's word (`blocked` reads `asking`; no word yet reads `starting`; a word this union does not know reads `idle`).
 */
export function activityOf(s: TableTicket, facts: TicketFacts): Activity | null {
  if (!isOpen(s)) {
    return null;
  }
  if (s.session === null || facts.current.get(s.session) !== s.slug) {
    return "none";
  }
  if (facts.down.has(s.session) || !facts.host.has(s.session)) {
    return "stopped";
  }
  if (facts.incident.has(s.session)) {
    return "incident";
  }
  switch (facts.host.get(s.session)) {
    case "working":
      return "working";
    case "blocked":
      return "asking";
    case null:
    case undefined:
      return "starting";
    default:
      return "idle";
  }
}

/** An activity in words, the workspace's own for working and idle. */
export function activityWord(a: Activity, vocab: Vocab): string {
  switch (a) {
    case "stopped":
      return activityText("stopped");
    case "incident":
      return activityText("incident");
    case "asking":
      return activityText("asking");
    case "working":
    case "idle":
      return capitalise(stateWord(vocab, "live", a));
    case "starting":
      return activityText("starting");
    case "none":
      return activityText("none");
    default:
      return a satisfies never;
  }
}

/** What an activity means, said on hover after its word. */
export function activityDetail(a: Activity, vocab: Vocab, incident: string | null): string {
  switch (a) {
    case "stopped":
      return activityText("stoppedDetail");
    case "incident":
      return incident === null || incident === ""
        ? activityText("incidentDetail")
        : activityText("incidentRetries", { incident });
    case "asking":
      return activityText("askingDetail");
    case "working":
      return activityText("workingDetail");
    case "idle":
      return activityText("idleDetail");
    case "starting":
      return activityText("startingDetail");
    case "none":
      return activityText("noneDetail", { ticket: word(vocab, "ticket") });
    default:
      return a satisfies never;
  }
}
