import type {
  SessionNode,
  SessionStatus,
  Snapshot,
  TableTicket,
} from "@overlord/api/client/types.gen";
import type { Vocab } from "@overlord/api/vocab";
import { storedSaidText } from "../i18n/said";
import { sessionNodes } from "../node/sessionNode";
import { capitalise } from "../text";
import { stateWord, word } from "../vocab";
import { statusText } from "./status.i18n";
import { waitingSentence, waitingWords } from "./waiting";

/** A ticket's status as the list pages draw it, in the order they rank what needs the eye first. */
export const STATUSES = ["stopped", "stalled", "working", "between", "open", "done"] as const;
export type StatusKey = (typeof STATUSES)[number];

/**
 * What a session is doing: its session stopped, its current ticket stalled (an open alert), in a turn, between turns on
 * a ticket, or idle without one.
 */
export const SESSION_STATUSES = ["stopped", "stalled", "working", "between", "idle"] as const;
export type SessionStatusKey = (typeof SESSION_STATUSES)[number];

/** Whether a ticket has an open alert (`subject_alerts`: a stall, a turn its session never started). */
function stalled(s: TableTicket): boolean {
  return (s.alerts ?? []).length > 0;
}

/** Any status a badge draws: a ticket's or a session's. */
export type BadgeStatus = StatusKey | SessionStatusKey;

/**
 * What the snapshot says of the sessions a ticket's status and activity read: whose session is down (its pane gone), who
 * is in a turn (its `status` working), each session's current ticket (`currentTickets`), the session host's word for each
 * session `status` lists (`working`, `idle`, `blocked`; null before its first answer), the open provider incident's
 * error on each session that has one (`status.incidents`), and the node each session placed on a node runs on.
 */
export type TicketFacts = {
  readonly down: ReadonlySet<string>;
  readonly busy: ReadonlySet<string>;
  readonly current: ReadonlyMap<string, string>;
  readonly host: ReadonlyMap<string, string | null>;
  readonly incident: ReadonlyMap<string, string>;
  readonly nodes: ReadonlyMap<string, SessionNode>;
};

/** An open ticket: overlord's light ticket is open until it is closed. */
export function isOpen(s: TableTicket): boolean {
  return s.closed === null;
}

/** Whether a session is on a ticket: open, held, and its session's current one (`currentTickets`), not one behind it. */
export function isCurrent(s: TableTicket, facts: TicketFacts): boolean {
  return isOpen(s) && s.session !== null && facts.current.get(s.session) === s.slug;
}

/** Overlord's queue order (`created`, then slug): a session works its open tickets oldest first. */
export function queueOrder(a: TableTicket, b: TableTicket): number {
  return (a.created ?? "").localeCompare(b.created ?? "") || a.slug.localeCompare(b.slug);
}

/** Each session's current ticket, by session: its oldest open one, the rest waiting behind it in its queue. */
export function currentTickets(subjects: readonly TableTicket[]): ReadonlyMap<string, string> {
  const current = new Map<string, string>();
  for (const s of subjects.filter(isOpen).toSorted(queueOrder)) {
    if (s.session !== null && !current.has(s.session)) {
      current.set(s.session, s.slug);
    }
  }
  return current;
}

/** The facts a ticket's status and activity read, from the snapshot's table and status. */
export function ticketFacts(panel: Snapshot): TicketFacts {
  const sessions = panel.status?.sessions ?? [];
  return {
    busy: new Set(sessions.filter((a) => a.status === "working").map((a) => a.name)),
    current: currentTickets(panel.table.subjects ?? []),
    down: new Set(sessions.filter((a) => a.pane_gone).map((a) => a.name)),
    host: new Map(sessions.map((a) => [a.name, a.status])),
    incident: new Map((panel.status?.incidents ?? []).map((i) => [i.session, i.error])),
    nodes: sessionNodes(panel),
  };
}

/** Whether a row weighs a ticket's open alerts into its status: the Inbox and the side panel do (the default); the
 * Tasks table does not, so a held ticket never reads stalled there. */
export type StatusOpts = { readonly alerts?: boolean };

/**
 * A ticket's status from the facts the snapshot carries: done once closed; open while no session holds it; stopped while
 * its session's agent is (its pane gone); stalled while it has an open alert (unless `opts.alerts` is false); open
 * while it waits behind its session's current ticket; else in a turn or between turns.
 */
export function statusOf(s: TableTicket, facts: TicketFacts, opts: StatusOpts = {}): StatusKey {
  if (!isOpen(s)) {
    return "done";
  }
  if (s.session === null) {
    return "open";
  }
  if (facts.down.has(s.session)) {
    return "stopped";
  }
  if (opts.alerts !== false && stalled(s)) {
    return "stalled";
  }
  if (facts.current.get(s.session) !== s.slug) {
    return "open";
  }
  return facts.busy.has(s.session) ? "working" : "between";
}

/** The facts a chat reads from the session's own process, fresher than the snapshot's. */
type SessionLive = { readonly running: boolean; readonly busy: boolean };

/** One session's state: what every page that names the session draws, so no two of them disagree. */
export type SessionState = {
  readonly name: string;
  readonly status: SessionStatusKey;
  /** The ticket it works now (its oldest open one); null when it holds none. */
  readonly task: TableTicket | null;
  /** Why it stopped or stalled, in a few words; null when nothing is wrong or the snapshot gives no reason. */
  readonly reason: string | null;
};

/** Whether a status asks for the owner: the session's agent stopped, or its ticket stalled. */
function needsYou(status: BadgeStatus): boolean {
  return status === "stopped" || status === "stalled";
}

/**
 * Why a session's agent is down, in the owner's words rather than the operator's ("pane gone"): `ended` when its session
 * on the session host is gone, `not-running` when its process is not up. Lowercase, for `count` sessions ("their sessions
 * ended"), so the Alerts banner can run it on; every page that names a stopped session says it through this.
 */
export function stopReason(how: "ended" | "not-running", count = 1): string {
  return statusText(how === "ended" ? "ended" : "notRunning", { n: count });
}

/**
 * A session's state from the snapshot, and from its process when a chat reads it (`live`): stopped while its pane is
 * gone (the main session: while no rpc child holds its home) or its process is not running, else stalled while its current
 * ticket has an open alert (unless `opts.alerts` is false, as the Tasks panel passes: a held ticket's stall is the
 * ticket's, not the session's), else working in a turn, else between turns on its current ticket, else idle. An ended
 * session explains a process not running too, so it wins the reason; a stall's reason is its alert's detail.
 */
export function sessionState(
  panel: Snapshot,
  name: string,
  live?: SessionLive,
  opts: StatusOpts = {},
): SessionState {
  const subjects = panel.table.subjects ?? [];
  const slug = currentTickets(subjects).get(name);
  const task = subjects.find((s) => s.slug === slug) ?? null;
  const own = (panel.status?.sessions ?? []).find((a) => a.name === name);
  const paneGone = own?.pane_gone === true;
  const main = panel.table.workspace.main === name;
  const notRunning = live?.running === false || (main && panel.status?.main_bound === false);
  // The chat's stream knows whether a turn runs before the next snapshot does.
  const busy =
    live?.busy ?? (main ? panel.main_now?.state === "working" : own?.status === "working");
  let status: SessionStatusKey = "idle";
  if (paneGone || notRunning) {
    status = "stopped";
  } else if (opts.alerts !== false && task !== null && stalled(task)) {
    status = "stalled";
  } else if (busy) {
    status = "working";
  } else if (task !== null) {
    status = "between";
  }
  return { name, reason: reasonOf(status, paneGone, task), status, task };
}

/** Why a session stopped or stalled, from the facts that made it so. */
function reasonOf(
  status: SessionStatusKey,
  paneGone: boolean,
  task: TableTicket | null,
): string | null {
  if (status === "stopped") {
    return capitalise(stopReason(paneGone ? "ended" : "not-running"));
  }
  const alert = storedSaidText(task?.alerts?.[0]?.detail ?? "");
  return status === "stalled" && alert !== "" ? capitalise(alert) : null;
}

/**
 * The workspace's sessions that need the owner, stopped before stalled: every worker of the table not retired. The main
 * session is left out: its own banner says when it is offline.
 */
export function sessionAttention(panel: Snapshot): SessionState[] {
  return (panel.table.sessions ?? [])
    .filter((a) => a.retired === null)
    .map((a) => sessionState(panel, a.name))
    .filter((a) => needsYou(a.status))
    .toSorted((a, b) => SESSION_STATUSES.indexOf(a.status) - SESSION_STATUSES.indexOf(b.status));
}

/** The profile to print beside a session's name, or null when it only repeats the name ("Lead", the main session). */
export function profileBeside(name: string, profile: string): string | null {
  const trimmed = profile.trim();
  return trimmed === "" || trimmed.toLowerCase() === name.trim().toLowerCase() ? null : trimmed;
}

/**
 * The profile a chat header prints beside its session: the workspace's word for a special profile (the main session, a
 * scout, a reviewer), or none for a worker or a bare session, whose profile names nothing its name does not already.
 */
export function chatProfile(
  name: string,
  session: Pick<SessionStatus, "main" | "profile">,
  vocab: Vocab,
): string | null {
  if (session.main) {
    return profileBeside(name, word(vocab, "main-session", { sentence: true }));
  }
  const { profile } = session;
  if (profile === null || profile === "worker" || profile === "lead") {
    return null;
  }
  return profileBeside(name, word(vocab, profile, { sentence: true }));
}

/**
 * The profile of a session in the workspace's words, every one named (a worker too), for the explanation a tap opens: the
 * header's own line (`chatProfile`) leaves out what its name already says. Null for a session with none.
 */
export function profileWord(
  session: Pick<SessionStatus, "main" | "profile">,
  vocab: Vocab,
): string | null {
  if (session.main) {
    return word(vocab, "main-session", { sentence: true });
  }
  return session.profile === null ? null : word(vocab, session.profile, { sentence: true });
}

/**
 * What the snapshot holds of why a session is in its state, as sentences: why it stopped or stalled, or, between turns, what
 * its ticket waits on (the few words, then the sentence they stand for). Empty when the state explains itself.
 */
export function whyLines(state: Pick<SessionState, "reason" | "status" | "task">): string[] {
  if (state.reason !== null) {
    return [state.reason];
  }
  const waiting = state.status === "between" ? state.task?.waiting : undefined;
  return waiting === undefined
    ? []
    : [waitingWords(waiting), waitingSentence(waiting)].filter((s) => s !== "");
}

/** A status in words, the workspace's own where the vocabulary has one. */
export function statusWord(key: BadgeStatus, vocab: Vocab): string {
  switch (key) {
    case "stopped":
      return statusText("stopped");
    case "stalled":
      return statusText("stalled");
    case "between":
      return capitalise(stateWord(vocab, "live", "between"));
    case "working":
    case "idle":
      return capitalise(stateWord(vocab, "live", key));
    case "open":
      return capitalise(stateWord(vocab, "ticket", "open"));
    case "done":
      return capitalise(stateWord(vocab, "ticket", "done"));
    default:
      return key satisfies never;
  }
}
