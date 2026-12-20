/**
 * The one locale every date, time, number and list the page writes is formatted in. The interface is written in English,
 * so its dates are too: a browser set to French would otherwise print "15 janv." beside "2m ago".
 */
export const LOCALE = "en";

const FULL = new Intl.DateTimeFormat(LOCALE, {
  day: "numeric",
  hour: "numeric",
  minute: "numeric",
  month: "numeric",
  second: "numeric",
  year: "numeric",
});

/**
 * An instant in full (`12/15/2026, 9:05:03 AM`), as `toLocaleString(LOCALE)` writes it (its default fields, spelled
 * out), from one formatter built once rather than one per call.
 */
export function fullDateTime(ms: number): string {
  return FULL.format(ms);
}

/** A time of day in English (`9:05 AM`): every clock time the page shows. */
export function clockTime(ms: number): string {
  return new Date(ms).toLocaleTimeString(LOCALE, { hour: "numeric", minute: "2-digit" });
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
 * even at 0 (a span under half a second reads `0s`). In English, as the page's own words around them are.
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
const NARROW = new Map<Unit, Intl.DurationFormat>();

function narrow(unit: Unit, options: Intl.DurationFormatOptions): Intl.DurationFormat {
  let format = NARROW.get(unit);
  if (format === undefined) {
    format = new Intl.DurationFormat("en", options);
    NARROW.set(unit, format);
  }
  return format;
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
 * A span of time in its two largest units, narrow: `5h 34m`, `2d 3h`, `14m`, `40s`. The second is left out when it is
 * zero, and seconds never follow minutes. A negative span reads as its size.
 */
export function spanTwo(ms: number): string {
  const s = Math.round(Math.abs(ms) / 1000);
  const i = UNITS.findIndex(([, size]) => s >= size);
  const first = UNITS[i] ?? UNITS[3];
  const second = i === -1 ? undefined : UNITS[i + 1];
  const count = Math.floor(s / first[1]);
  const head = narrow(first[0], first[2]).format({ [`${first[0]}s`]: count });
  if (second === undefined || first[0] === "minute") {
    return head;
  }
  const rest = Math.floor((s - count * first[1]) / second[1]);
  return rest === 0
    ? head
    : `${head} ${narrow(second[0], second[2]).format({ [`${second[0]}s`]: rest })}`;
}

/** `12m ago`, `in 12m`. */
const RELATIVE = new Intl.RelativeTimeFormat(LOCALE, { style: "narrow" });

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
  return RELATIVE.format(ms > now ? count : -count, unit);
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
  return at.toLocaleDateString(LOCALE, {
    day: "numeric",
    month: "short",
    ...(at.getFullYear() === new Date(now).getFullYear() ? {} : { year: "numeric" }),
  });
}

/** Epoch milliseconds of `seconds`, a wire timestamp. */
export function msOf(seconds: number): number {
  return seconds * SECOND_MS;
}
