import type {
  ReviewerSession,
  RunView,
  SlotRow,
  Snapshot,
  StandingSession,
  TrainView,
  WatcherOut,
} from "@overlord/api/client/types.gen";
import { isReviewer, standingSessions } from "@overlord/api/snapshot";
import type { Vocab } from "@overlord/api/vocab";
import { type SessionStatusKey, sessionState } from "../sessions/status";
import { clockTime, DAY_MS, instant, spanShort } from "../time";
import { stateWord, word } from "../vocab";
import { roleRowsText } from "./rows.i18n";

/**
 * Which standing role a row is: the orchestrator and the review pool (sessions that stay up), a source's scans, the
 * ticket watchers, or a job the overlord runs on a timer; in the order the table groups them.
 */
export type RoleKind = "orchestrator" | "reviewer" | "scout" | "watcher" | "job";
export const ROLE_KINDS: readonly RoleKind[] = [
  "orchestrator",
  "reviewer",
  "scout",
  "watcher",
  "job",
];

/**
 * Where one ticket's watcher stands: `held`, no session is on its ticket so nothing updates it; `failing`, its last
 * run failed (until a run succeeds); `stale`, no success in three intervals; `new`, it has not run yet; `ok`.
 */
export type WatcherState = "held" | "failing" | "stale" | "new" | "ok";
/** The states worst first: the order the lines and the summary's counts go in. */
const WATCHER_STATES: readonly WatcherState[] = ["failing", "stale", "held", "new", "ok"];

/** A watcher state as a line says it. */
export function watcherStateText(state: WatcherState): string {
  switch (state) {
    case "new":
      return roleRowsText("stateNew");
    case "held":
      return roleRowsText("stateHeld");
    case "failing":
      return roleRowsText("stateFailing");
    case "stale":
      return roleRowsText("stateStale");
    case "ok":
      return roleRowsText("stateOk");
  }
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

/** The watchers' facts: the model they call (`watchers.model`), whether they run, and one line per open ticket. */
export type WatchersFacts = {
  readonly model: string;
  readonly enabled: boolean;
  /** Worst state first, then by title. */
  readonly lines: readonly WatcherLine[];
};

/** Since when they all fail, as far as overlordd knows: the newest success among them, ` since 19:08` or ` for 2d`. */
function failingSince(lines: readonly WatcherLine[], now: number): string {
  const oks = lines.flatMap((l) => (l.lastOk === null ? [] : [l.lastOk]));
  if (oks.length === 0) {
    return roleRowsText("noneSucceeded");
  }
  const newest = Math.max(...oks);
  return now - newest < DAY_MS
    ? roleRowsText("sinceClock", { time: clockTime(newest) })
    : roleRowsText("sinceSpan", { span: spanShort(now - newest) });
}

/**
 * The watchers at a glance: `off`; `no open tasks to watch`; `3 watchers, all ok`; `3 watchers, all failing since
 * 19:08`; `5 watchers: 2 failing, 1 stale, 2 ok`.
 */
export function watchersSummary(facts: WatchersFacts, vocab: Vocab, now: number): string {
  const { enabled, lines } = facts;
  if (!enabled) {
    return roleRowsText("off");
  }
  if (lines.length === 0) {
    return roleRowsText("noOpen", { tickets: word(vocab, "ticket", { many: true }) });
  }
  const n = lines.length;
  if (lines.every((l) => l.state === "failing")) {
    return roleRowsText("allFailing", { n, since: failingSince(lines, now) });
  }
  if (lines.every((l) => l.state === "ok")) {
    return roleRowsText("allOk", { n });
  }
  const parts = WATCHER_STATES.flatMap((state) => {
    const k = lines.filter((l) => l.state === state).length;
    return k === 0 ? [] : [`${k} ${watcherStateText(state)}`];
  });
  return roleRowsText("mixed", { n, parts: parts.join(", ") });
}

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
  /** A standing session's name; a scout's word; the watchers' word; a job's word. */
  readonly name: string;
  /** What a scout watches; "" for the others. */
  readonly source: string;
  /** When it comes next, epoch ms: a scout's next scan, a job's next firing; null for none. */
  readonly next: number | null;
  /** A scout's or a job's last run; null for a standing session, which runs no scheduled run. */
  readonly run: RunView | null;
  /** An errored run's reason, "" otherwise. */
  readonly detail: string;
  /** A standing session's facts; null for a scout, the watchers or a job. */
  readonly session: StandingFacts | null;
  /** The watchers' facts; null for every other row. */
  readonly watchers: WatchersFacts | null;
  /**
   * Whether it is at work now: a scout's or a job's run running, the orchestrator in a turn, a reviewer reviewing
   * with its session up.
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
    return roleRowsText("noMergeSlots", { idle });
  }
  return [
    waiting === 0 ? null : roleRowsText("waiting", { n: waiting }),
    called === 0 ? null : roleRowsText("called", { n: called }),
    expired === 0 ? null : roleRowsText("expired", { n: expired }),
    assembling === 0 ? null : roleRowsText("assembling", { n: assembling }),
    live === 0 ? null : roleRowsText("live", { n: live }),
  ]
    .filter((x) => x !== null)
    .join(", ");
}

/** A train's line: `o/r#main train #20 live · Ann`, `o/r#main train (assembling) · Ann`, and `· driver gone`. */
export function trainLine(t: TrainView): string {
  const state =
    t.state === "live"
      ? roleRowsText("trainStateLive")
      : t.state === "assembling"
        ? roleRowsText("trainStateAssembling")
        : t.state;
  const name =
    t.pr === null
      ? roleRowsText("trainAssembling")
      : roleRowsText("trainNumbered", { pr: t.pr, state });
  const stale = t.stale ? roleRowsText("driverGone") : "";
  return `${t.repo}#${t.base} ${name} · ${t.driver}${stale}`;
}

/** What a reviewer is doing: the request it reviews while it reviews one, else that it is idle. */
function reviewerDoing(s: StandingSession | ReviewerSession, idle: string): string {
  if (!isReviewer(s) || s.state !== "reviewing" || (s.reviewing ?? "") === "") {
    return roleRowsText("noReview", { idle });
  }
  return s.held_minutes === null
    ? roleRowsText("reviewing", { request: s.reviewing ?? "" })
    : roleRowsText("reviewingFor", { minutes: s.held_minutes, request: s.reviewing ?? "" });
}

/** The merge slots the board lists: every live one that rides no train and is not a train's own pull request. */
export function boardSlots(status: Snapshot["status"]): SlotRow[] {
  if (status === null) {
    return [];
  }
  const trains = status.merge_trains.filter((t) => t.state === "assembling" || t.state === "live");
  const trainPrs = new Set(trains.map((t) => `${t.repo}#${t.pr ?? ""}`));
  return status.merge_slots.filter(
    (t) => t.train === null && !trainPrs.has(`${t.repo}#${t.pr ?? ""}`),
  );
}

/**
 * The workspace's standing roles as the table's rows: the orchestrator and each reviewer with its live state, model,
 * last activity and what it does; each source switched on with its next scan and last run; the ticket watchers, one
 * row with their model and a line per open ticket; then each job with its run and its cron row's next firing.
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
  const watchers: WatchersFacts = {
    enabled: status.watchers.enabled,
    lines: watcherLines(panel),
    model: status.watchers.model,
  };
  return [
    ...standingSessions(status).map((s): RoleRow => {
      const kind: RoleKind = s.profile === "orchestrator" ? "orchestrator" : "reviewer";
      const own = s.model ?? null;
      const live = sessionState(panel, s.name).status;
      const doing =
        kind === "orchestrator" ? orchestratorDoing(slots, trains, idle) : reviewerDoing(s, idle);
      return {
        detail: "",
        id: `${kind}:${s.name}`,
        kind,
        name: s.name,
        next: null,
        run: null,
        running:
          kind === "orchestrator"
            ? live === "working"
            : live !== "stopped" && isReviewer(s) && s.state === "reviewing",
        session: {
          active: instant(s.last_activity),
          doing,
          inherited: own === null && workspaceModel !== null,
          model: own ?? workspaceModel,
          status: live,
          slots: kind === "orchestrator" ? slots : [],
          trains: kind === "orchestrator" ? trains : [],
          carried: kind === "orchestrator" ? carried : [],
        },
        source: "",
        watchers: null,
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
        watchers: null,
      }),
    ),
    // Switched off with no ticket left showing a state, the watchers are no role at all.
    ...(watchers.enabled || watchers.lines.length > 0
      ? [
          {
            detail: "",
            id: "watcher",
            kind: "watcher",
            name: word(vocab, "watcher", { many: true, sentence: true }),
            next: null,
            run: null,
            // A run lasts seconds and has no turn to show: the row is never at work.
            running: false,
            session: null,
            source: "",
            watchers,
          } satisfies RoleRow,
        ]
      : []),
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
        watchers: null,
      }),
    ),
  ];
}

/** How many rows of the Roles & jobs table are at work now (`RoleRow.running`). */
export function runningRoles(panel: Snapshot): number {
  return roleRows(panel).filter((r) => r.running).length;
}
