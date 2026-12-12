/**
 * The Schedules section's rows as the page draws them: overlordd writes two rows per schedule (its crontab text,
 * `cron.<name>`, and its switch, `cron.<name>.enabled`); the page shows them as one line, the switch beside the text's
 * words and an Edit.
 */
import type { SettingRow } from "@overlord/api/client/types.gen";

/** The schedule's own row: its crontab text is the row's value, written through `cron add`. */
export function isScheduleRow(row: SettingRow): boolean {
  return row.source === "crons.schedule";
}

/** The switch row of a schedule: written through `cron enable` and `cron disable`. */
export function isScheduleSwitch(row: SettingRow): boolean {
  return row.source === "crons.enabled";
}

const SWITCH_SUFFIX = ".enabled";

/** The id of the switch row that belongs to the schedule row `schedule`. */
export function switchIdOf(schedule: SettingRow): string {
  return `${schedule.id}${SWITCH_SUFFIX}`;
}

/** The id of the schedule row a switch row belongs to. */
export function scheduleIdOf(switchRow: SettingRow): string {
  return switchRow.id.slice(0, -SWITCH_SUFFIX.length);
}
