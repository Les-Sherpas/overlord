import type { Snapshot } from "@overlord/api/client/types.gen";
import { workSessions } from "@overlord/api/snapshot";
import type { Vocab } from "@overlord/api/vocab";
import { stopReason } from "../sessions/status";
import { taskOfSession } from "../sessions/taskOfSession";
import { word } from "../vocab";

/** What the main session is asked to do about an alert: the verb and its object ("restart Gus"), and the message it gets. */
export type Remedy = {
  readonly verb: string;
  readonly message: string;
};

/**
 * One drawn alert: the episode keys it covers (`crates/overlord/src/swarm/alerts.rs`; dismissing it dismisses them
 * all), the sessions it names (each a link to its chat) and the title of the task each runs now (the Tasks table
 * names tasks, never sessions; a session between tasks has none), what happened and what it means for the owner in
 * plain words, the few words the folded list names it by, the system's own text (a provider's error) for the Details,
 * and what the main session can be asked to do about it, none for an alert whose raiser (a host alert) has no remedy.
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
 * The banner's alerts, as `crates/overlord/src/swarm/alerts.rs` reads them from the snapshot's facts, one per kind
 * rather than one per session: the sessions the session host runs with no session record of this workspace, the
 * sessions whose session stopped, the supervisor's provider incidents (each its own model and error), and the host
 * alerts a process outside overlordd raised through the API
 * (`PUT /api/host-alerts/{key}`). A ticket's own alerts (a stall) are drawn on its row. Dismissed episodes are left out.
 * Most severe first, as the Tasks table orders its rows: a session with no record (it can do nothing at all and no row
 * of the workspace names it) before a stop (the session takes no work at all), before a stuck model, a host alert last;
 * a phone folds all but the first, so the first must be the one that costs most to miss.
 */
export function readAlerts(snapshot: Snapshot, v: Vocab): Alert[] {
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
      short: `${listed(stopped)} stopped`,
      // The vocabulary's "pane gone" is the operator's word; the owner sees what the ticket rows say.
      what: "stopped",
      why: stoppedWhy("ended", gone.length),
    });
  }
  for (const incident of snapshot.status?.incidents ?? []) {
    const model = incident.model ?? "its model";
    found.push({
      sessions: [incident.session],
      detail: incident.error,
      keys: [`incident:${incident.session}:${incident.since ?? ""}`],
      remedy: {
        message: `${incident.session} is ${word(v, "alert.stuck")} ${model}: the provider answers "${incident.error}". Switch ${incident.session} to a model that works so it can carry on.`,
        verb: `switch ${incident.session}'s model`,
      },
      short: `${incident.session} stuck`,
      what: `${word(v, "alert.stuck")} ${model}`,
      why: "the model's provider keeps failing its requests, so it can't work",
    });
  }
  for (const host of snapshot.host_alerts) {
    found.push({
      sessions: [],
      detail: null,
      keys: [host.id],
      remedy: null,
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
