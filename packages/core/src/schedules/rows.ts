import type { ScheduleRow, UserSchedule } from "@overlord/api/client/types.gen";
import { instant } from "../time";
import { describeSchedule } from "./cron";

/** The action of a user schedule's row: every other cron row is the system's (seeded, host or Vigie's). */
export const USER_ACTION = "schedule.dispatch";

/** Whose a row is: the user's own schedule, or one the overlord keeps (changed in Settings → Schedules). */
export type ScheduleKind = "user" | "system";

/** Where a row stands: firing, switched off, or an agent's proposal waiting for the user to enable it. */
export type ScheduleState = "on" | "paused" | "to-enable";

/** How a row's last run ended. */
export type LastRun = {
  /** The run's own word: a user schedule's `dispatched` or `failed`, a system row's `last_status` (`ok`, `error`…). */
  readonly status: string;
  readonly failed: boolean;
  /** When it ran, epoch ms. */
  readonly at: number | null;
  /** The ticket a user schedule's run dispatched, by slug. */
  readonly ticket: string | null;
  /** Why a user schedule's run failed. */
  readonly error: string | null;
};

type Common = {
  /** Its key in the URL and the dock: `user:<name>` or `system:<name>`. */
  readonly id: string;
  /** What names it in the table: a user schedule's title, a system row's name. */
  readonly label: string;
  /** Its cron expression. */
  readonly expression: string;
  /** The expression in words; null for a shape there are none for, shown as written. */
  readonly words: string | null;
  readonly state: ScheduleState;
  /** When it fires next, epoch ms: null while it is off or never. */
  readonly next: number | null;
  /** Its last run; null while it never ran. */
  readonly last: LastRun | null;
};

/** One row of the Schedules table. */
export type ScheduleTableRow =
  | (Common & { readonly kind: "user"; readonly schedule: UserSchedule })
  | (Common & { readonly kind: "system"; readonly cron: ScheduleRow });

/** A row's key in the URL and the dock. */
export function scheduleId(kind: ScheduleKind, name: string): string {
  return `${kind}:${name}`;
}

/** The key the form for a new schedule opens under: no row's, every row's key naming its kind first. */
export const NEW_SCHEDULE_ID = "new";

function stateOf(enabled: boolean, proposedBy: string | null): ScheduleState {
  if (proposedBy !== null) {
    return "to-enable";
  }
  return enabled ? "on" : "paused";
}

/** A user schedule as a row: its newest run is its last one. */
export function userRow(schedule: UserSchedule): ScheduleTableRow {
  const [run] = schedule.runs;
  const state = stateOf(schedule.enabled, schedule.proposed_by);
  return {
    expression: schedule.schedule,
    id: scheduleId("user", schedule.name),
    kind: "user",
    label: schedule.title,
    last:
      run === undefined
        ? null
        : {
            at: instant(run.at),
            error: run.error,
            failed: run.status === "failed",
            status: run.status,
            ticket: run.ticket,
          },
    next: state === "on" ? instant(schedule.next_run) : null,
    schedule,
    state,
    words: describeSchedule(schedule.schedule),
  };
}

/** A system cron row as a row. */
export function systemRow(cron: ScheduleRow): ScheduleTableRow {
  return {
    cron,
    expression: cron.schedule,
    id: scheduleId("system", cron.name),
    kind: "system",
    label: cron.name,
    last:
      cron.last_status === null
        ? null
        : {
            at: instant(cron.last_run),
            error: null,
            failed: cron.last_status === "error",
            status: cron.last_status,
            ticket: null,
          },
    // An off schedule fires nowhere: it keeps only how its last run ended.
    next: cron.enabled ? instant(cron.next_run) : null,
    state: cron.enabled ? "on" : "paused",
    words: describeSchedule(cron.schedule),
  };
}

/**
 * The table's rows: the user's schedules first (`GET /api/schedules`, none while unread or refused), then every cron row
 * of the snapshot that is not one (action other than `schedule.dispatch`), each list in the order overlordd gives it.
 */
export function scheduleRows(
  crons: readonly ScheduleRow[] | null,
  schedules: readonly UserSchedule[],
): ScheduleTableRow[] {
  return [
    ...schedules.map(userRow),
    ...(crons ?? []).filter((cron) => cron.action !== USER_ACTION).map(systemRow),
  ];
}

/** How loudly a row calls for the owner: a failed last run is down; an agent's proposal waits on the user, like an ask. */
export function scheduleAttention(row: ScheduleTableRow): "destructive" | "info" | undefined {
  if (row.last?.failed === true) {
    return "destructive";
  }
  return row.state === "to-enable" ? "info" : undefined;
}
