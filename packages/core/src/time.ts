import { locale } from "./i18n/language";

/**
 * Each formatter the page reuses, by locale and name, built on first use in that locale: the page formats in the panel's
 * language (`locale()`), never the browser's, so a date reads in the language of the words around it.
 */
const FORMATTERS = new Map<
  string,
  Intl.DateTimeFormat | Intl.RelativeTimeFormat | Intl.DurationFormat
>();

function formatter<F extends Intl.DateTimeFormat | Intl.RelativeTimeFormat | Intl.DurationFormat>(
  name: string,
  build: (at: string) => F,
): F {
  const key = `${locale()} ${name}`;
  let found = FORMATTERS.get(key) as F | undefined;
  if (found === undefined) {
    found = build(locale());
    FORMATTERS.set(key, found);
  }
  return found;
}

/**
 * An instant in full (`12/15/2026, 9:05:03 AM`, `15/12/2026 09:05:03`), as `toLocaleString(locale())` writes it (its
 * default fields, spelled out).
 */
export function fullDateTime(ms: number): string {
  return formatter(
    "full",
    (at) =>
      new Intl.DateTimeFormat(at, {
        day: "numeric",
        hour: "numeric",
        minute: "numeric",
        month: "numeric",
        second: "numeric",
        year: "numeric",
      }),
  ).format(ms);
}

/** A time of day (`9:05 AM`, `09:05`): every clock time the page shows. */
export function clockTime(ms: number): string {
  return new Date(ms).toLocaleTimeString(locale(), { hour: "numeric", minute: "2-digit" });
}

/** An instant as epoch ms: an ISO string, or a number that is already ms. Null for none or an unreadable one. */
export function instant(at: string | number | null | undefined): number | null {
  if (at === null || at === undefined) {
    return null;
  }
  const ms = typeof at === "number" ? at : Date.parse(at);
  return Number.isFinite(ms) ? ms : null;
}

/**
 * The units a span reads in, largest first: their length in seconds and the options of their narrow form (`12m`), drawn
 * even at 0 (a span under half a second reads `0s`), in the panel's language.
 */
const UNITS = [
  ["day", 86_400, { daysDisplay: "always", style: "narrow" }],
  ["hour", 3_600, { hoursDisplay: "always", style: "narrow" }],
  ["minute", 60, { minutesDisplay: "always", style: "narrow" }],
  ["second", 1, { secondsDisplay: "always", style: "narrow" }],
] as const satisfies readonly (readonly [string, number, Intl.DurationFormatOptions])[];

type Unit = (typeof UNITS)[number][0];

/**
 * Each unit's narrow form, built on first use, never at load: a browser without `Intl.DurationFormat` (before Firefox
 * 136) still loads the page.
 */
function narrow(unit: Unit, options: Intl.DurationFormatOptions): Intl.DurationFormat {
  return formatter(`narrow ${unit}`, (at) => new Intl.DurationFormat(at, options));
}

/** A span's size in its largest unit, whole units only: 3 h 59 min is 3 hours. */
function largest(ms: number) {
  const s = Math.round(Math.abs(ms) / 1000);
  const [unit, size, options] = UNITS.find(([, size]) => s >= size) ?? UNITS[3];
  return { count: Math.floor(s / size), options, unit };
}

/** A span of time in its largest unit only: `40s`, `12m`, `3h`, `5d`; a negative span reads as its size. */
export function spanShort(ms: number): string {
  const { count, options, unit } = largest(ms);
  return narrow(unit, options).format({ [`${unit}s`]: count });
}

/**
 * How long ago `at` was, `12m ago`, or `in 12m` for an instant still ahead (a deadline, a next run); empty for none. A
 * past event's label ("Asked …", "updated …") reads `agoPast`, so a clock ahead of this one never dates it ahead.
 */
export function ago(at: string | number | null | undefined, now: number): string {
  const ms = instant(at);
  if (ms === null) {
    return "";
  }
  const { count, unit } = largest(now - ms);
  // Now itself is past: `-0` reads `0s ago`.
  return formatter(
    "relative",
    (at) => new Intl.RelativeTimeFormat(at, { style: at === "en" ? "narrow" : "short" }),
  ).format(ms > now ? count : -count, unit);
}

/**
 * How long ago a past event `at` was, `12m ago`; an instant ahead of this clock (a skewed one, or a fixture's) reads as
 * now, `0s ago`, never `in 33d`. Empty for none.
 */
export function agoPast(at: string | number | null | undefined, now: number): string {
  const ms = instant(at);
  return ms === null ? "" : ago(Math.min(ms, now), now);
}

/** Units of time in the page's milliseconds: wire timestamps are epoch seconds, the page's clock epoch milliseconds. */
export const SECOND_MS = 1000;
export const MINUTE_MS = 60 * SECOND_MS;
export const HOUR_MS = 60 * MINUTE_MS;
export const DAY_MS = 24 * HOUR_MS;
/** Past a week an age reads as a day, not a count of days (`agoOrDay`). */
export const WEEK_MS = 7 * DAY_MS;

/** How long ago `ms` was under a week (`2h ago`), past it the day (`30 Oct`, the year too when not this one's). */
export function agoOrDay(ms: number, now: number): string {
  if (now - ms < WEEK_MS) {
    return ago(ms, now);
  }
  const at = new Date(ms);
  return at.toLocaleDateString(locale(), {
    day: "numeric",
    month: "short",
    ...(at.getFullYear() === new Date(now).getFullYear() ? {} : { year: "numeric" }),
  });
}

/** Epoch milliseconds of `seconds`, a wire timestamp. */
export function msOf(seconds: number): number {
  return seconds * SECOND_MS;
}
