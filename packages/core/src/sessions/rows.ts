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
import { sessionRowsText } from "./rows.i18n";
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
import type { StateShape } from "./tag";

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
   * session's current one, parked on a wait, handed back), so the state is from before and nothing updates it. A row
   * draws a held state dimmed, with `heldMark`.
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
const HELD_BY: Partial<Record<WaitingOn["kind"], Parameters<typeof sessionRowsText>[0]>> = {
  queued: "queued",
  session_gone: "sessionGone",
  unassigned: "unassigned",
  wait: "parked",
};

/** A held state's mark: when it was last read true, and what stopped it ("as of 2 hours ago, before it parked"). */
export function heldMark(s: TableTicket, now: number): string {
  const at = s.watcher?.last_ok ?? s.watcher?.state?.updated_at;
  const by = (s.waiting === undefined ? undefined : HELD_BY[s.waiting.kind]) ?? "paused";
  return sessionRowsText("heldMark", { ago: agoPast(at, now), by: sessionRowsText(by) });
}

/** A row's state as its chip draws it: what a live change compares, and what it keeps of the chip it replaced. */
export function stateShape(r: SubjectRow): StateShape {
  return { held: r.held, reason: r.state?.waiting_on, tag: r.state?.current_status };
}

/**
 * One row of the Tasks table: a ticket, and its place in the table's default order. `from` is the state a live update
 * just replaced, for the moments the row marks it; absent on a first draw and once the mark is gone.
 */
export type PanelRow = SubjectRow & { readonly order: number; readonly from?: StateShape };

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
