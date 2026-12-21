/**
 * A schedule as overlordd reads it: one or more five-field crontab expressions joined by `;`, on the Europe/Paris wall
 * clock, weekday 0 or 7 = Sunday, day of month AND day of week when both are given. `croner` is the same crontab
 * library the daemon runs (its Rust port), so a schedule it accepts here is one the daemon accepts, and its next fire
 * times are the daemon's. `cronstrue` words the expressions the builder's own sentences do not cover.
 */
import { Cron } from "croner";
import cronstrue from "cronstrue";
import { DAY_MS } from "../time";
import { FIELD_NAMES, type Fields, parseFields, presetOf, single, timeText } from "./cronFields";

/** The clock every schedule runs on (`overlord_core::state::TZ`). */
export const SCHEDULE_ZONE = "Europe/Paris";

const DAY_NAMES = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

/** The expressions of a schedule, trimmed, empty ones dropped. */
function expressionsOf(schedule: string): string[] {
  return schedule
    .split(";")
    .map((part) => part.trim())
    .filter((part) => part !== "");
}

function compiled(expression: string): Cron {
  return new Cron(expression, {
    legacyMode: false,
    mode: "5-part",
    paused: true,
    timezone: SCHEDULE_ZONE,
  });
}

/** croner's names for the fields, as the schedule's own words call them. */
const FIELD_WORDS: readonly (readonly [RegExp, string])[] = [
  [/dayOfMonth/gu, "day"],
  [/dayOfWeek/gu, "weekday"],
];

function refusal(error: unknown): string {
  const message = (error instanceof Error ? error.message : String(error)).replace(
    /^CronPattern:\s*/u,
    "",
  );
  return FIELD_WORDS.reduce((text, [pattern, word]) => text.replace(pattern, word), message);
}

/** Why the daemon would refuse `schedule`, or null when it takes it. */
export function checkSchedule(schedule: string): string | null {
  const parts = expressionsOf(schedule);
  if (parts.length === 0) {
    return "Enter a schedule: five fields, minute hour day month weekday.";
  }
  for (const part of parts) {
    const found = part.split(/\s+/u).length;
    if (found !== FIELD_NAMES.length) {
      return `“${part}” has ${found} ${found === 1 ? "field" : "fields"}: a schedule has five (minute hour day month weekday).`;
    }
    try {
      compiled(part);
    } catch (error) {
      return refusal(error);
    }
  }
  return null;
}

/** The next `count` times `schedule` fires after `from`, epoch ms, earliest first; none for an invalid schedule. */
export function nextRuns(schedule: string, from: number, count: number): number[] {
  if (checkSchedule(schedule) !== null) {
    return [];
  }
  const runs = expressionsOf(schedule).flatMap((part) =>
    compiled(part)
      .nextRuns(count, new Date(from))
      .map((date) => date.getTime()),
  );
  return [...new Set(runs)].sort((a, b) => a - b).slice(0, count);
}

function ordinal(n: number): string {
  const tens = n % 100;
  if (tens >= 11 && tens <= 13) {
    return `${n}th`;
  }
  return `${n}${["th", "st", "nd", "rd"][n % 10] ?? "th"}`;
}

function listed(items: readonly string[]): string {
  const last = items.at(-1) ?? "";
  return items.length < 2 ? last : `${items.slice(0, -1).join(", ")} and ${last}`;
}

function weekdays(days: readonly number[]): string {
  if (days.length === 7) {
    return "day";
  }
  if (days.join() === "1,2,3,4,5") {
    return "weekday";
  }
  return listed(days.map((d) => DAY_NAMES[d] ?? ""));
}

/** A step starts at :00 again each hour, so a non-divisor has a shorter final gap. */
function minuteStepWords(step: number): string {
  if (60 % step === 0) {
    return `Every ${step} minutes`;
  }
  const minutes = Array.from(
    { length: Math.ceil(60 / step) },
    (_, i) => `:${String(i * step).padStart(2, "0")}`,
  );
  return `Every hour at ${listed(minutes)}`;
}

/** The sentence for fields a preset says completely. */
function presetWords(f: Fields): string | null {
  const minute = single(f.minute) ?? 0;
  const hour = single(f.hour) ?? 0;
  switch (presetOf(f)) {
    case "minutes":
      return f.minute.kind === "step" ? minuteStepWords(f.minute.step) : "Every minute";
    case "hourly":
      return minute === 0 ? "Every hour" : `Every hour at :${String(minute).padStart(2, "0")}`;
    case "daily":
      return `Every day at ${timeText(hour, minute)}`;
    case "weekly":
      return f.weekday.kind === "at"
        ? `Every ${weekdays(f.weekday.values)} at ${timeText(hour, minute)}`
        : null;
    case "monthly":
      return `On the ${ordinal(single(f.day) ?? 1)} of every month at ${timeText(hour, minute)}`;
    case "custom":
      return everyHours(f);
  }
}

/** An hour step at one minute and nothing else, such as every six hours: a schedule overlordd seeds. */
function everyHours(f: Fields): string | null {
  const minute = single(f.minute);
  const rest = [f.day, f.month, f.weekday].every((field) => field.kind === "every");
  if (minute === null || f.hour.kind !== "step" || !rest) {
    return null;
  }
  const at = minute === 0 ? "" : ` at :${String(minute).padStart(2, "0")}`;
  return `Every ${f.hour.step} hours${at}`;
}

function describeExpression(expression: string): string | null {
  const fields = parseFields(expression);
  const own = fields === null ? null : presetWords(fields);
  if (own !== null) {
    return own;
  }
  try {
    return cronstrue.toString(expression, { use24HourTimeFormat: true, verbose: false });
  } catch {
    return null;
  }
}

/** `schedule` in words (`Every day at 04:17`, `Every 5 minutes`); null for an invalid schedule. */
export function describeSchedule(schedule: string): string | null {
  if (checkSchedule(schedule) !== null) {
    return null;
  }
  const words = expressionsOf(schedule).map(describeExpression);
  return words.every((w) => w !== null) ? words.join("; ") : null;
}

function zoned(ms: number): Record<string, string> {
  const parts = new Intl.DateTimeFormat("en-GB", {
    day: "numeric",
    hour: "2-digit",
    hour12: false,
    minute: "2-digit",
    month: "short",
    timeZone: SCHEDULE_ZONE,
    weekday: "short",
    year: "numeric",
  }).formatToParts(ms);
  return Object.fromEntries(parts.map((p) => [p.type, p.value]));
}

function dayKey(ms: number): string {
  const { year, month, day } = zoned(ms);
  return `${year}-${month}-${day}`;
}

/**
 * A fire time on the schedule's clock: `today 04:17`, `tomorrow 04:17`, else `Wed 9 Dec, 04:17`. A `Europe/Paris`
 * day is 23 to 25 hours, so tomorrow is the day of `now` plus 24 hours, which holds but an hour either side of a
 * clock change.
 */
export function formatRun(ms: number, now: number): string {
  const { weekday, day, month, hour, minute } = zoned(ms);
  const time = `${hour}:${minute}`;
  if (dayKey(ms) === dayKey(now)) {
    return `today ${time}`;
  }
  if (dayKey(ms) === dayKey(now + DAY_MS)) {
    return `tomorrow ${time}`;
  }
  return `${weekday} ${day} ${month}, ${time}`;
}
