import type { Snapshot } from "@overlord/api/client/types.gen";
import { workSessions } from "@overlord/api/snapshot";
import { stopReason } from "../sessions/status";
import { taskOfSession } from "../sessions/taskOfSession";
import { clockTime, instant } from "../time";

/** What the main session is asked to do about an alert: the verb and its object ("restart Gus"), and the message it gets. */
export type Remedy = {
  readonly verb: string;
  readonly message: string;
};

/**
 * One drawn alert: the episode keys it covers (`crates/overlord/src/swarm/alerts.rs`; dismissing it dismisses them
 * all), the sessions it names (each a link to its chat) and the title of the task each runs now (the Tasks table
 * names tasks, never sessions; a session between tasks has none), what happened and what it means for the owner in
 * plain words, the few words the folded list names it by, the system's own text for the Details, what the main
 * session can be asked to do about it (none for an alert whose raiser has no remedy), what ends it by itself, as the
 * Blockers cards say it after "clears when", and when its condition started holding, when the fact says.
 */
export type Alert = {
  readonly keys: readonly string[];
  readonly sessions: readonly string[];
  readonly tasks: Readonly<Record<string, string>>;
  readonly what: string;
  readonly why: string;
  readonly short: string;
  readonly detail: string | null;
  readonly remedy: Remedy | null;
  readonly clears: string;
  readonly since: string | null;
};

/**
 * The sessions the session host runs that the workspace has no live row for (`status.unrecorded`, a row deleted or
 * renamed in place while its child kept running): they are in no list of the workspace, so this is the only place the
 * owner sees one. Nothing to ask for: overlordd stops its child by itself, and starting it again would need its row
 * back.
 */
function unrecordedAlerts(snapshot: Snapshot): Omit<Alert, "tasks">[] {
  return (snapshot.status?.unrecorded ?? []).map((ghost) => ({
    // No session name: no list of the workspace names it, so a link to its chat would open nothing.
    sessions: [],
    detail: null,
    keys: [`unrecorded:${ghost.name}`],
    remedy: null,
    clears: `overlordd stops ${ghost.name}'s child`,
    since: null,
    short: `${ghost.name} has no record`,
    what: `${ghost.name} runs with no session record`,
    why: `${ghost.reason === "retired" ? "its sessions row is retired" : "its sessions row was deleted"}, so it can do nothing: every call it makes is refused`,
  }));
}

/** The sessions whose session is not running on the session host: their tickets say so on the row too. */
export function downSessions(snapshot: Snapshot): ReadonlySet<string> {
  return new Set(
    workSessions(snapshot.status)
      .filter((a) => a.pane_gone)
      .map((a) => a.name),
  );
}

/** "Gus", "Gus and Hal", "Gus, Hal and Ivy". */
export function listed(items: readonly string[]): string {
  return items.length < 2
    ? (items[0] ?? "")
    : `${items.slice(0, -1).join(", ")} and ${items.at(-1)}`;
}

/** What a stop means for the owner, after its reason: "its session ended, so it takes no work and answers no messages". */
export function stoppedWhy(how: "ended" | "not-running", count = 1): string {
  const one = count === 1;
  return `${stopReason(how, count)}, so ${one ? "it takes" : "they take"} no work and ${one ? "answers" : "answer"} no messages`;
}

/**
 * What the main session is asked about stopped sessions: restart them, told why they stopped. The banner, the home's strip and a
 * stopped session's chat all ask it.
 */
export function stoppedRemedy(
  sessions: readonly string[],
  how: "ended" | "not-running" = "ended",
): Remedy {
  const names = listed(sessions);
  const one = sessions.length === 1;
  return {
    message: `${names} stopped: ${stopReason(how, sessions.length)}. Restart ${one ? "it" : "them"}.`,
    verb: `restart ${names}`,
  };
}

/**
 * The banner's alerts, read from the snapshot's facts, one per kind rather than one per session: the sessions the
 * session host runs with no session record of this workspace, the sessions whose session stopped, and the host alerts a
 * process outside overlordd raised through the API (`PUT /api/host-alerts/{key}`). Each is drawn only while its
 * condition holds at `now`: a host alert past its `expires` is gone even when the snapshot still lists it. A provider
 * incident is no alert: it is the `provider-incident` card on the session's ticket, which clears by itself. A ticket's
 * own alerts (a stall) are drawn on its row. Dismissed episodes are left out.
 * Most severe first, as the Tasks table orders its rows: a session with no record (it can do nothing at all and no row
 * of the workspace names it) before a stop (the session takes no work at all), a host alert last; a phone folds all
 * but the first, so the first must be the one that costs most to miss.
 */
export function readAlerts(snapshot: Snapshot, now: number): Alert[] {
  const dismissed = new Set(snapshot.dismissed);
  const found: Omit<Alert, "tasks">[] = unrecordedAlerts(snapshot);
  const sessions = workSessions(snapshot.status);
  const gone = sessions.filter((a) => a.pane_gone && !dismissed.has(`pane:${a.name}`));
  if (gone.length > 0) {
    const stopped = gone.map((a) => a.name);
    found.push({
      sessions: stopped,
      detail: null,
      keys: gone.map((a) => `pane:${a.name}`),
      remedy: stoppedRemedy(stopped),
      clears: `${listed(stopped)} ${stopped.length === 1 ? "runs" : "run"} again`,
      since: null,
      short: `${listed(stopped)} stopped`,
      // The vocabulary's "pane gone" is the operator's word; the owner sees what the ticket rows say.
      what: "stopped",
      why: stoppedWhy("ended", gone.length),
    });
  }
  for (const host of snapshot.host_alerts) {
    const expires = instant(host.expires);
    if (expires !== null && expires <= now) {
      continue;
    }
    found.push({
      sessions: [],
      detail: null,
      keys: [host.id],
      remedy: null,
      clears:
        expires === null
          ? "the process that raised it clears it"
          : `the process that raised it clears it, or at ${clockTime(expires)}`,
      since: host.since,
      short: host.what,
      what: host.what,
      why: host.why,
    });
  }
  return found
    .filter((a) => a.keys.some((k) => !dismissed.has(k)))
    .map((a) => ({
      ...a,
      tasks: Object.fromEntries(
        a.sessions.flatMap((s) => {
          const task = taskOfSession(snapshot, s);
          return task === null ? [] : [[s, task.title]];
        }),
      ),
    }));
}
