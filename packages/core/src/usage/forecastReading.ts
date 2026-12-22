import { HOUR_MS, LOCALE } from "../time";
import { type Forecast, type ForecastPoint, type ForecastRefill, forecastMoment } from "./forecast";
import { countdown } from "./mimic-status";

/** Clamps an instant into the horizon. The scrub's readings, cursor stops and words live in this module. */
const clampTo = (forecast: Forecast, at: number): number =>
  Math.min(forecast.end, Math.max(forecast.start, at));

/** The level at `at`, a refill's instant read after it. */
function levelAt(points: readonly ForecastPoint[], at: number): number {
  const first = points[0];
  const last = points.at(-1);
  if (first === undefined || last === undefined) {
    return 0;
  }
  if (at <= first.at) {
    return first.leftPct;
  }
  if (at >= last.at) {
    return last.leftPct;
  }
  let i = 0;
  while (i + 1 < points.length && (points[i + 1]?.at ?? Infinity) <= at) {
    i += 1;
  }
  const from = points[i];
  const to = points[i + 1];
  if (from === undefined || to === undefined) {
    return last.leftPct;
  }
  return from.leftPct + ((to.leftPct - from.leftPct) * (at - from.at)) / (to.at - from.at);
}

/** What the week holds at one instant: what the scrub's readout says. */
export type ForecastReading = {
  readonly at: number;
  readonly leftPct: number;
  /** The level on the second curve; null without one. */
  readonly altLeftPct: number | null;
  /** The refills landing exactly at `at` (the level is read after them). */
  readonly refills: readonly ForecastRefill[];
  readonly locked: boolean;
  /** Locked: when a refill lifts the pool, null when none does this week. Not locked: when it next empties, null when it does not. */
  readonly until: number | null;
};

/** Exact-end depletion has no interval: the curve reaches zero but has no time left to sit there. */
function depletesAtEnd(forecast: Forecast): boolean {
  return forecast.points.at(-1)?.leftPct === 0 && forecast.lockouts.at(-1)?.to !== forecast.end;
}

/** The week at `at`, clamped into the horizon. */
export function forecastAt(forecast: Forecast, at: number): ForecastReading {
  const t = clampTo(forecast, at);
  const leftPct = levelAt(forecast.points, t);
  const locked = leftPct <= 0;
  let until: number | null = null;
  if (locked) {
    const inside = forecast.lockouts.find((l) => l.from <= t && t <= l.to);
    if (
      inside !== undefined &&
      (inside.to < forecast.end || levelAt(forecast.points, forecast.end) > 0)
    ) {
      until = inside.to;
    }
  } else {
    until =
      forecast.lockouts.find((l) => l.from > t)?.from ??
      (depletesAtEnd(forecast) ? forecast.end : null);
  }
  return {
    at: t,
    leftPct,
    altLeftPct: forecast.alt === null ? null : levelAt(forecast.alt.points, t),
    refills: forecast.refills.filter((r) => r.at === t),
    locked,
    until,
  };
}

/** Each actual refill or lockout transition after now, including one at the end of the horizon. */
export function forecastEvents(forecast: Forecast): readonly number[] {
  const times = new Set<number>();
  for (const refill of forecast.refills) {
    times.add(refill.at);
  }
  for (const { from, to } of forecast.lockouts) {
    if (from > forecast.start) {
      times.add(from);
    }
    // A real recovery at the end already appears as a refill; otherwise this interval was truncated.
    if (to < forecast.end) {
      times.add(to);
    }
  }
  if (depletesAtEnd(forecast)) {
    times.add(forecast.end);
  }
  return [...times].sort((a, b) => a - b);
}

const localOffset = (at: number): number => new Date(at).getTimezoneOffset() * 60_000;
const roundHour = (at: number): number =>
  Math.round((at - localOffset(at)) / HOUR_MS) * HOUR_MS + localOffset(at);
const floorHour = (at: number): number =>
  Math.floor((at - localOffset(at)) / HOUR_MS) * HOUR_MS + localOffset(at);
const ceilHour = (at: number): number =>
  Math.ceil((at - localOffset(at)) / HOUR_MS) * HOUR_MS + localOffset(at);

/**
 * Where a pointer at `at` lands: on the nearest event (or on `start`, the "now" end) within `toleranceMs`, else on the
 * nearest whole hour of the viewer's clock.
 */
export function snapCursor(forecast: Forecast, at: number, toleranceMs: number): number {
  const t = clampTo(forecast, at);
  let best: number | null = null;
  let distance = Infinity;
  for (const event of [forecast.start, ...forecastEvents(forecast)]) {
    const d = Math.abs(event - t);
    if (d <= toleranceMs && d < distance) {
      best = event;
      distance = d;
    }
  }
  return best ?? clampTo(forecast, roundHour(t));
}

/** `cursor` (null: now) moved by `deltaMs`, a whole number of hours, onto the viewer's whole hours. */
export function stepCursor(forecast: Forecast, cursor: number | null, deltaMs: number): number {
  const from = clampTo(forecast, cursor ?? forecast.start);
  const base = deltaMs > 0 ? floorHour(from) : ceilHour(from);
  return clampTo(forecast, base + deltaMs);
}

/**
 * The event after (`direction` 1) or before (-1) `cursor` (null: now); going back past the first event lands on now.
 * Null when there is nowhere to go.
 */
export function jumpCursor(
  forecast: Forecast,
  cursor: number | null,
  direction: 1 | -1,
): number | null {
  const from = clampTo(forecast, cursor ?? forecast.start);
  const events = forecastEvents(forecast);
  if (direction > 0) {
    return events.find((e) => e > from) ?? null;
  }
  const before = events.findLast((e) => e < from);
  if (before !== undefined) {
    return before;
  }
  return from > forecast.start ? forecast.start : null;
}

/** The local midnights inside the horizon: where the day ticks go. */
export function forecastDays(forecast: Forecast): readonly number[] {
  const days: number[] = [];
  const day = new Date(forecast.start);
  day.setHours(24, 0, 0, 0);
  while (day.getTime() < forecast.end) {
    days.push(day.getTime());
    day.setDate(day.getDate() + 1);
    day.setHours(0, 0, 0, 0);
  }
  return days;
}

/** A run of refills close together, which the chart draws as one chip. */
export type RefillGroup = {
  readonly at: number;
  readonly refills: readonly ForecastRefill[];
  /** Points of the pool the group gives back. */
  readonly gainPct: number;
};

/** The refills grouped while each lies less than `gapMs` after the group's first. */
export function groupRefills(refills: readonly ForecastRefill[], gapMs: number): RefillGroup[] {
  const groups: { at: number; refills: ForecastRefill[]; gainPct: number }[] = [];
  for (const refill of refills) {
    const group = groups.at(-1);
    if (group !== undefined && refill.at - group.at < gapMs) {
      group.refills.push(refill);
      group.gainPct += refill.gainPct;
    } else {
      groups.push({ at: refill.at, refills: [refill], gainPct: refill.gainPct });
    }
  }
  return groups;
}

/** The readout's words, one fact each so the view lays them out. */
export type ForecastReadout = {
  /** "Now" or "Wed 14:00". */
  readonly when: string;
  /** "42% left". */
  readonly left: string;
  /** "Work refills +11%" when a refill lands at the instant. */
  readonly refill: string | null;
  /** "lockout in 1d 3h", "locked until Fri 14:00" or "locked for the rest of the week". */
  readonly lock: string | null;
  readonly locked: boolean;
  /** The whole readout in one sentence, for a screen reader. */
  readonly spoken: string;
};

export function forecastReadout(
  forecast: Forecast,
  reading: ForecastReading,
  locale: string = LOCALE,
  timeZone?: string,
): ForecastReadout {
  const when = reading.at <= forecast.start ? "Now" : forecastMoment(reading.at, locale, timeZone);
  const left = `${Math.round(reading.leftPct)}% left`;
  let refill: string | null = null;
  if (reading.refills.length > 0) {
    const labels = reading.refills.map((r) => r.account);
    const names =
      labels.length <= 2
        ? new Intl.ListFormat(locale, { type: "conjunction" }).format(labels)
        : `${labels.length} accounts`;
    const gain = Math.round(reading.refills.reduce((sum, r) => sum + r.gainPct, 0));
    refill = `${names} ${labels.length === 1 ? "refills" : "refill"} ${gain > 0 ? `+${gain}%` : "(pool already full)"}`;
  }
  let lock: string | null = null;
  if (reading.locked && reading.at === forecast.end && depletesAtEnd(forecast)) {
    lock = "lockout starts here";
  } else if (reading.locked) {
    lock =
      reading.until === null
        ? "locked for the rest of the week"
        : `locked until ${forecastMoment(reading.until, locale, timeZone)}`;
  } else if (reading.until !== null) {
    lock = `lockout in ${countdown(reading.until - reading.at)}`;
  }
  return {
    when,
    left,
    refill,
    lock,
    locked: reading.locked,
    spoken: [when, left, refill, lock].filter((part) => part !== null).join(", "),
  };
}
