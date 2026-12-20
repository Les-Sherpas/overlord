import type {
  AskJson,
  SessionNode,
  Snapshot,
  TableTicket,
  TicketState,
  WaitingOn,
} from "@overlord/api/client/types.gen";
import { agoPast } from "../time";
import { type Activity, activityOf } from "./activity";
import { attentionRank } from "./attention";
import {
  isCurrent,
  isOpen,
  queueOrder,
  STATUSES,
  type StatusKey,
  type StatusOpts,
  statusOf,
  type TicketFacts,
  ticketFacts,
} from "./status";
import type { TaskStatusKey } from "./taskStatus";
import { type WaitActor, waitSentence } from "./waitSentence";

/** A ticket, its status, its session's activity and its watcher's state as every page draws them. */
export type SubjectRow = {
  readonly subject: TableTicket;
  readonly status: StatusKey;
  /** What its session does now (`activityOf`): the dot before its title; null once it is closed. */
  readonly activity: Activity | null;
  /** The open provider incident's error while its activity is `incident`, else null. */
  readonly incident: string | null;
  /** The watcher's last state: its progress, state tag and summary; null until the watcher first wrote one. */
  readonly state: TicketState | null;
  /**
   * Whether that state is held (`WatcherOut.held`): the ticket is open and no session is on it (queued behind its
   * session's current one, handed back), or it waits on a card or task link and its session wrote nothing new for a
   * while, so the state is from before. A row draws a held state dimmed, with `heldMark`.
   */
  readonly held: boolean;
  /**
   * The asks its session holds pending for the owner, oldest first, while the ticket is that session's current one (a
   * ticket queued behind it is not what asks); empty otherwise. A row with one reads as waiting on the owner.
   */
  readonly asks: readonly AskJson[];
  /** The node its session runs on (`HomeView.node`), drawn as a badge beside its title; null for a session this machine
   * runs, and for a ticket no session holds. */
  readonly node: SessionNode | null;
};

/** A ticket's status as a row draws it, with those of the snapshot's pending `asks` that are its session's while it
 * runs the ticket. The table hides a ticket's open alerts (`opts.alerts: false`), so a held ticket never reads stalled
 * there; its side panel keeps them (the default). */
export function subjectRow(
  s: TableTicket,
  facts: TicketFacts,
  asks: readonly AskJson[],
  opts: StatusOpts = {},
): SubjectRow {
  const state = s.watcher?.state ?? null;
  const activity = activityOf(s, facts);
  return {
    activity,
    asks: isCurrent(s, facts) ? asks.filter((a) => a.session === s.session) : [],
    held: state !== null && s.watcher?.held === true,
    incident:
      activity === "incident" && s.session !== null
        ? (facts.incident.get(s.session) ?? null)
        : null,
    node: s.session === null ? null : (facts.nodes.get(s.session) ?? null),
    state,
    status: statusOf(s, facts, opts),
    subject: s,
  };
}

/** What stopped a held state, by what its ticket waits on; any other wait reads "it paused". */
const HELD_BY: Partial<Record<WaitingOn["kind"], string>> = {
  blocker: "it was held",
  dep: "it waited on another task",
  queued: "it was queued",
  session_gone: "its session left",
  unassigned: "its session let it go",
};

/**
 * Who a held state waits on, in words: "waits for you", "waits on a PR", "waits on a task", "waits on a session", "waits
 * on a timer"; null for any other hold (queued, handed back), whose age is the fact worth reading.
 */
export function heldOn(s: TableTicket): string | null {
  const w = s.waiting;
  // Only a card or a dependency says who it waits on; any other hold's age is the fact worth reading.
  if (
    w === undefined ||
    (w.card === undefined && w.kind !== "dep" && w.kind !== "ask" && w.kind !== "merge_awaits_user")
  ) {
    return null;
  }
  // The actor alone: it reads neither titles nor the clock.
  return HELD_ON[waitSentence(s, w, { now: 0, titles: new Map(), vocab: {} }).actor];
}

/** Who a held state waits on, by the actor of its wait sentence. */
const HELD_ON: Readonly<Record<WaitActor, string | null>> = {
  other: null,
  pr: "waits on a PR",
  session: "waits on a session",
  task: "waits on a task",
  timer: "waits on a timer",
  you: "waits for you",
};

/**
 * When a held state was last read from new turns: the state's own stamp (overlordd writes it on every read that found
 * some), not `last_ok`, which a run with nothing new moves too.
 */
export function heldAt(s: TableTicket): string | undefined {
  return s.watcher?.state?.updated_at ?? s.watcher?.last_ok ?? undefined;
}

/** A held state's mark: when it was last read true, and what stopped it ("as of 2 hours ago, before it parked", "as of
 * 2 hours ago, waiting on B12"). */
export function heldMark(s: TableTicket, now: number): string {
  const at = heldAt(s);
  const on = heldOn(s);
  if (on !== null) {
    return `as of ${agoPast(at, now)}, ${on}`;
  }
  const by = (s.waiting === undefined ? undefined : HELD_BY[s.waiting.kind]) ?? "it paused";
  return `as of ${agoPast(at, now)}, before ${by}`;
}

/**
 * One row of the Tasks table: a ticket, and its place in the table's default order. `from` is the status a live update
 * just replaced, for the moments the row marks it; absent on a first draw and once the mark is gone.
 */
export type PanelRow = SubjectRow & { readonly order: number; readonly from?: TaskStatusKey };

/**
 * The Tasks table's rows: every ticket, one flat list with no session in it. The sessions that run them are machinery
 * the table never shows, so the main session's own work (it holds no task) is left out. The open tickets come first,
 * what needs the eye first: by attention (down, stuck, then waiting on the owner: `attentionRank`), then by status
 * (stopped, then in a turn, between turns, then the ones nobody works yet), each status in queue order; then the
 * closed ones, newest first.
 */
export function panelRows(panel: Snapshot): PanelRow[] {
  const facts = ticketFacts(panel);
  const main = panel.table.workspace.main ?? "";
  const noAlerts: StatusOpts = { alerts: false };
  const tickets = (panel.table.subjects ?? [])
    .filter((s) => main === "" || s.session !== main)
    .map((s) => subjectRow(s, facts, panel.asks, noAlerts));
  const open = tickets
    .filter((r) => isOpen(r.subject))
    .toSorted(
      (a, b) =>
        attentionRank(a) - attentionRank(b) ||
        STATUSES.indexOf(a.status) - STATUSES.indexOf(b.status) ||
        queueOrder(a.subject, b.subject),
    );
  const closed = tickets
    .filter((r) => !isOpen(r.subject))
    .toSorted((a, b) => (b.subject.closed ?? "").localeCompare(a.subject.closed ?? ""));
  return [...open, ...closed].map((r, order) => ({ ...r, order }));
}

/**
 * How many tickets run now: the rows the Tasks table draws in a turn or between turns, a live session on each. A
 * ticket whose session is down (stopped) or queued behind its session's current one (open) does not run.
 */
export function runningTickets(panel: Snapshot): number {
  return panelRows(panel).filter((r) => r.status === "working" || r.status === "between").length;
}
