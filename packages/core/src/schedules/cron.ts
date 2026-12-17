/**
 * A schedule as overlordd reads it: one or more five-field crontab expressions joined by `;`, on the Europe/Paris wall
 * clock, weekday 0 or 7 = Sunday, day of month AND day of week when both are given. `croner` is the same crontab
 * library the daemon runs (its Rust port), so a schedule it accepts here is one the daemon accepts, and its next fire
 * times are the daemon's. `cronstrue` words the expressions the builder's own sentences do not cover.
 */
import { Cron } from "croner";
import cronstrue from "cronstrue";
import "cronstrue/locales/fr";
import { currentLanguage, locale } from "../i18n/language";
import { DAY_MS } from "../time";
import { cronText } from "./cron.i18n";
import { FIELD_NAMES, type Fields, parseFields, presetOf, single, timeText } from "./cronFields";

/** The clock every schedule runs on (`overlord_core::state::TZ`). */
export const SCHEDULE_ZONE = "Europe/Paris";

/** Weekday `d` (0 Sunday) in the current language: 1 January 2023 was a Sunday. */
function dayName(d: number): string {
  return new Intl.DateTimeFormat(locale(), { timeZone: "UTC", weekday: "long" }).format(
    Date.UTC(2023, 0, 1 + d),
  );
}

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
    return cronText("empty");
  }
  for (const part of parts) {
    const found = part.split(/\s+/u).length;
    if (found !== FIELD_NAMES.length) {
      return cronText("fieldCount", { n: found, part });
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
  if (currentLanguage() === "fr") {
    return n === 1 ? `${n}er` : String(n);
  }
  const tens = n % 100;
  if (tens >= 11 && tens <= 13) {
    return `${n}th`;
  }
  return `${n}${["th", "st", "nd", "rd"][n % 10] ?? "th"}`;
}

function listed(items: readonly string[]): string {
  const last = items.at(-1) ?? "";
  return items.length < 2 ? last : cronText("and", { items: items.slice(0, -1).join(", "), last });
}

function weeklyWords(days: readonly number[], time: string): string {
  if (days.length === 7) {
    return cronText("everyDayAt", { time });
  }
  if (days.join() === "1,2,3,4,5") {
    return cronText("everyWeekdayAt", { time });
  }
  return cronText("everyDaysAt", { days: listed(days.map(dayName)), time });
}

function minuteText(minute: number): string {
  return String(minute).padStart(2, "0");
}

/** The sentence for fields a preset says completely. */
function presetWords(f: Fields): string | null {
  const minute = single(f.minute) ?? 0;
  const hour = single(f.hour) ?? 0;
  const time = timeText(hour, minute);
  switch (presetOf(f)) {
    case "minutes":
      return f.minute.kind === "step"
        ? cronText("everyMinutes", { n: f.minute.step })
        : cronText("everyMinute");
    case "hourly":
      return minute === 0
        ? cronText("everyHour")
        : cronText("everyHourAt", { minute: minuteText(minute) });
    case "daily":
      return cronText("everyDayAt", { time });
    case "weekly":
      return f.weekday.kind === "at" ? weeklyWords(f.weekday.values, time) : null;
    case "monthly":
      return cronText("monthlyAt", { nth: ordinal(single(f.day) ?? 1), time });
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
  return minute === 0
    ? cronText("everyHours", { n: f.hour.step })
    : cronText("everyHoursAt", { minute: minuteText(minute), n: f.hour.step });
}

function describeExpression(expression: string): string | null {
  const fields = parseFields(expression);
  const own = fields === null ? null : presetWords(fields);
  if (own !== null) {
    return own;
  }
  try {
    return cronstrue.toString(expression, {
      locale: currentLanguage(),
      use24HourTimeFormat: true,
      verbose: false,
    });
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
  const parts = new Intl.DateTimeFormat(locale(), {
    day: "numeric",
    hour: "2-digit",
    hourCycle: "h23",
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
    return cronText("today", { time });
  }
  if (dayKey(ms) === dayKey(now + DAY_MS)) {
    return cronText("tomorrow", { time });
  }
  return cronText("runOn", { day: day ?? "", month: month ?? "", time, weekday: weekday ?? "" });
}
