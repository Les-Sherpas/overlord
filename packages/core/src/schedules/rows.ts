import type { ScheduleRow } from "@overlord/api/client/types.gen";
import { instant } from "../time";
import { describeSchedule } from "./cron";

/** One row of the Schedules table: a cron row as the page draws it. */
export type CronRow = {
  readonly name: string;
  readonly schedule: string;
  /** Its schedule in words; null for a shape it has none for, shown as written. */
  readonly words: string | null;
  readonly enabled: boolean;
  /** When it fires next, epoch ms: null while it is off or never. */
  readonly next: number | null;
  /** How its last run ended (`ok`, `error`, …); "" while it never ran. */
  readonly last: string;
  /** When that run was, epoch ms. */
  readonly lastRun: number | null;
};

/** The workspace's cron rows as the table's rows, in the order overlordd lists them. */
export function cronRows(crons: readonly ScheduleRow[] | null): CronRow[] {
  return (crons ?? []).map((cron) => ({
    enabled: cron.enabled,
    last: cron.last_status ?? "",
    lastRun: instant(cron.last_run),
    name: cron.name,
    // An off schedule fires nowhere: it keeps only how its last run ended.
    next: cron.enabled ? instant(cron.next_run) : null,
    schedule: cron.schedule,
    words: describeSchedule(cron.schedule),
  }));
}
