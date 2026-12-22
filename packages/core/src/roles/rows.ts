import type {
  RunView,
  SlotRow,
  Snapshot,
  TrainView,
  WatcherOut,
} from "@overlord/api/client/types.gen";
import { standingSessions } from "@overlord/api/snapshot";
import { type SessionStatusKey, sessionState } from "../sessions/status";
import { instant } from "../time";
import { stateWord, word } from "../vocab";

/**
 * Which standing role a row is: the orchestrator (a session that stays up), a source's scans, the ticket watchers, or
 * a job the overlord runs on a timer; in the order the table groups them.
 */
export type RoleKind = "orchestrator" | "scout" | "watcher" | "job";
export const ROLE_KINDS: readonly RoleKind[] = ["orchestrator", "scout", "watcher", "job"];

/**
 * Where one ticket's watcher stands: `held`, no session is on its ticket so nothing updates it; `failing`, its last
 * run failed (until a run succeeds); `stale`, no success in three intervals; `new`, it has not run yet; `ok`.
 */
export type WatcherState = "held" | "failing" | "stale" | "new" | "ok";
/** The states worst first: the order the lines go in. */
const WATCHER_STATES: readonly WatcherState[] = ["failing", "stale", "held", "new", "ok"];

/** A watcher state as a line says it. */
export function watcherStateText(state: WatcherState): string {
  return state === "new" ? "not run yet" : state;
}

/** The state overlordd's `watcher` block reads as; `held` wins, a run that failed is failing even when stale too. */
export function watcherState(w: WatcherOut): WatcherState {
  if (w.held) {
    return "held";
  }
  if (w.error !== null) {
    return "failing";
  }
  if (w.stale) {
    return "stale";
  }
  return w.state === null && w.last_ok === null ? "new" : "ok";
}

/** One open ticket's watcher: the ticket it watches, its state, its last success (epoch ms) and its last error verbatim. */
export type WatcherLine = {
  readonly slug: string;
  readonly title: string;
  readonly state: WatcherState;
  readonly lastOk: number | null;
  readonly error: string | null;
};

/**
 * One open ticket's watcher as a Roles & jobs row: its line, the model the watchers call (`watchers.model`), and
 * whether the watchers run (switched off, its last state stays as it was).
 */
export type WatcherFacts = {
  readonly line: WatcherLine;
  readonly model: string;
  readonly enabled: boolean;
};

/** Each open ticket's watcher overlordd keeps a row for, worst state first, then by title. */
export function watcherLines(panel: Snapshot): WatcherLine[] {
  return panel.table.subjects
    .flatMap((t): WatcherLine[] =>
      t.closed !== null || t.watcher === undefined
        ? []
        : [
            {
              error: t.watcher.error,
              lastOk: instant(t.watcher.last_ok),
              slug: t.slug,
              state: watcherState(t.watcher),
              title: t.title === "" ? t.slug : t.title,
            },
          ],
    )
    .sort(
      (a, b) =>
        WATCHER_STATES.indexOf(a.state) - WATCHER_STATES.indexOf(b.state) ||
        a.title.localeCompare(b.title),
    );
}

/** A standing session's facts: its live state, what it runs on, when it last acted and what it is doing now. */
type StandingFacts = {
  readonly status: SessionStatusKey;
  /** Its own model, else the workspace's; null when neither is set. */
  readonly model: string | null;
  /** Whether `model` is the workspace's rather than its own. */
  readonly inherited: boolean;
  /** Its last activity, epoch ms; null for none recorded. */
  readonly active: number | null;
  /** What it is doing, in a few words. */
  readonly doing: string;
  /** The merge slots behind `doing` that ride no train, the orchestrator's alone. */
  readonly slots: readonly SlotRow[];
  /** The open merge trains behind `doing`, the orchestrator's alone. */
  readonly trains: readonly TrainView[];
  /** The merge slots riding those trains, drawn under their train. */
  readonly carried: readonly SlotRow[];
};

/** One row of the Roles & jobs table. */
export type RoleRow = {
  readonly id: string;
  readonly kind: RoleKind;
  /** A standing session's name; a scout's word; a watcher's ticket title; a job's word. */
  readonly name: string;
  /** What a scout watches; "" for the others. */
  readonly source: string;
  /** When it comes next, epoch ms: a scout's next scan, a job's next firing; null for none. */
  readonly next: number | null;
  /** A scout's or a job's last run; null for a standing session, which runs no scheduled run. */
  readonly run: RunView | null;
  /** An errored run's reason, "" otherwise. */
  readonly detail: string;
  /** A standing session's facts; null for a scout, a watcher or a job. */
  readonly session: StandingFacts | null;
  /** A ticket watcher's facts; null for every other row. */
  readonly watcher: WatcherFacts | null;
  /**
   * Whether it is at work now: a scout's or a job's run running, the orchestrator in a turn.
   */
  readonly running: boolean;
};

/** An errored run's reason; "" for a run that has none to give. */
function reasonOf(run: RunView): string {
  return run.phase === "error" ? (run.detail ?? "") : "";
}

/**
 * What the orchestrator has on its plate: the merge slots waiting to be called, the ones it called, the ones whose call
 * lapsed, and the merge trains being assembled or live (a carried slot waits on its train, never on a call of its own).
 */
function orchestratorDoing(
  slots: readonly SlotRow[],
  trains: readonly TrainView[],
  idle: string,
): string {
  const count = (states: readonly SlotRow["state"][]) =>
    slots.filter((s) => states.includes(s.state)).length;
  const waiting = count(["ordered", "preparing", "ready"]);
  const called = count(["called"]);
  const expired = count(["expired"]);
  const assembling = trains.filter((t) => t.state === "assembling").length;
  const live = trains.filter((t) => t.state === "live").length;
  if (waiting + called + expired + assembling + live === 0) {
    return `${idle}, no merge slots`;
  }
  return [
    waiting === 0 ? null : `${waiting} merge slot${waiting === 1 ? "" : "s"} waiting`,
    called === 0 ? null : `${called} called`,
    expired === 0 ? null : `${expired} expired`,
    assembling === 0 ? null : `${assembling} train${assembling === 1 ? "" : "s"} assembling`,
    live === 0 ? null : `${live} train${live === 1 ? "" : "s"} live`,
  ]
    .filter((x) => x !== null)
    .join(", ");
}

/** A train's line: `o/r#main train #20 live · Ann`, `o/r#main train (assembling) · Ann`, and `· driver gone`. */
export function trainLine(t: TrainView): string {
  const name = t.pr === null ? "train (assembling)" : `train #${t.pr} ${t.state}`;
  const stale = t.stale ? " · driver gone" : "";
  return `${t.repo}#${t.base} ${name} · ${t.driver}${stale}`;
}

/** The merge slots the board lists: every live one that rides no train and is not a train's own pull request. */
export function boardSlots(status: Snapshot["status"]): SlotRow[] {
  if (status === null) {
    return [];
  }
  const trainPrs = new Set<string>();
  for (const train of status.merge_trains) {
    if (train.pr !== null && (train.state === "assembling" || train.state === "live")) {
      trainPrs.add(`${train.repo}#${train.pr}`);
    }
  }
  return status.merge_slots.filter(
    (slot) => slot.train === null && (slot.pr === null || !trainPrs.has(`${slot.repo}#${slot.pr}`)),
  );
}

/**
 * The workspace's standing roles as the table's rows: the orchestrator with its live state, model,
 * last activity and what it does; each source switched on with its next scan and last run; one row per open ticket's
 * watcher, worst state first, with the watchers' model; then each job with its run and its cron row's next firing.
 */
export function roleRows(panel: Snapshot): RoleRow[] {
  const { status, crons, vocab } = panel;
  if (status === null) {
    return [];
  }
  const workspaceModel = panel.table.workspace.model ?? null;
  const trains = status.merge_trains.filter((t) => t.state === "assembling" || t.state === "live");
  const slots = boardSlots(status);
  const carried = status.merge_slots.filter((t) => t.train !== null);
  const idle = stateWord(vocab, "live", "idle");
  const next = new Map((crons ?? []).map((cron) => [cron.name, cron.next_run]));
  const { enabled, model } = status.watchers;
  return [
    ...standingSessions(status).map((s): RoleRow => {
      const own = s.model ?? null;
      const live = sessionState(panel, s.name).status;
      const doing = orchestratorDoing(slots, trains, idle);
      return {
        detail: "",
        id: `orchestrator:${s.name}`,
        kind: "orchestrator",
        name: s.name,
        next: null,
        run: null,
        running: live === "working",
        session: {
          active: instant(s.last_activity),
          doing,
          inherited: own === null && workspaceModel !== null,
          model: own ?? workspaceModel,
          status: live,
          slots,
          trains,
          carried,
        },
        source: "",
        watcher: null,
      };
    }),
    ...(status.scouts ?? []).map(
      (scout): RoleRow => ({
        detail: reasonOf(scout.run),
        id: `scout:${scout.source}`,
        kind: "scout",
        name: word(vocab, "scout", { sentence: true }),
        next: instant(scout.next_scan),
        run: scout.run,
        running: scout.run.phase === "running",
        session: null,
        source: scout.source,
        watcher: null,
      }),
    ),
    // One row per open ticket a watcher keeps a row for, switched off or not: none, and the watchers are no role.
    ...watcherLines(panel).map(
      (line): RoleRow => ({
        detail: "",
        id: `watcher:${line.slug}`,
        kind: "watcher",
        name: line.title,
        next: null,
        run: null,
        // A run lasts seconds and has no turn to show: the row is never at work.
        running: false,
        session: null,
        source: "",
        watcher: { enabled, line, model },
      }),
    ),
    ...Object.entries(status.jobs ?? {}).map(
      ([job, state]): RoleRow => ({
        detail: reasonOf(state.run),
        id: `job:${job}`,
        kind: "job",
        name: word(vocab, job, { sentence: true }),
        next: instant(next.get(state.cron)),
        run: state.run,
        running: state.run.phase === "running",
        session: null,
        source: "",
        watcher: null,
      }),
    ),
  ];
}

/** How many rows of the Roles & jobs table are at work now (`RoleRow.running`). */
export function runningRoles(panel: Snapshot): number {
  return roleRows(panel).filter((r) => r.running).length;
}
