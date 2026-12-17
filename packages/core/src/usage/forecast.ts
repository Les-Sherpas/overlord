import type { UsageStatus } from "@overlord/api/client/types.gen";
import { locale as currentLocale } from "../i18n/language";
import { HOUR_MS, WEEK_MS } from "../time";
import { usageCoreText } from "./usageCore.i18n";

/**
 * The pool's share left over the coming week, from Mimic's menu bar projection (`UsageForecast.project`, contract
 * docs/specs/2026-12-08-usage-forecast.md): the curve falls at the consumption pace and steps up at every refill (an
 * account's 7-day window resetting). Percent of the whole pool, so it reads on the same scale as the status line's share
 * left. The second curve (`alt`), the lockout stretches and the scrub's readings are the web's own: Mimic's menu bar
 * does not draw them.
 */

/** How far ahead the graphic looks: `now` to `now + HORIZON_MS`. */
export const FORECAST_HORIZON_MS = WEEK_MS;

/** One account's 7-day window as the forecast needs it. */
export type ForecastAccount = {
  readonly label: string;
  /** Pro units (Pro 1, Max 5x 5, Ultra 10); null while the plan is unknown. */
  readonly weight: number | null;
  /** Epoch ms of the window's reset; null when the account reports none. */
  readonly resetsAt: number | null;
  /** The account's place in Mimic's list, the key the account list is linked by; defaults to its place in this list. */
  readonly index?: number;
};

export type ForecastPoint = {
  /** Epoch ms. */
  readonly at: number;
  /** 0..100. */
  readonly leftPct: number;
};

/** One account's window resetting inside the horizon. */
export type ForecastRefill = {
  readonly at: number;
  readonly account: string;
  /** The account's `ForecastAccount.index`. */
  readonly accountIndex: number;
  /** Points of the pool it gives back: the account's share, less what the pool could not hold above 100%. */
  readonly gainPct: number;
};

/** A stretch with the pool spent, from the moment it empties to the refill that lifts it (the horizon's end when none does). */
export type ForecastLockout = {
  readonly from: number;
  readonly to: number;
};

/** The same week at another pace: the other end of the range the pool's level is likely to fall in. */
export type ForecastAlt = {
  readonly pace: number;
  readonly points: readonly ForecastPoint[];
  readonly lockoutAt: number | null;
};

export type Forecast = {
  readonly start: number;
  readonly end: number;
  /** The share left at `start`. */
  readonly startLeftPct: number;
  /** The curve from `start` to `end`; a refill is two points at the same instant. */
  readonly points: readonly ForecastPoint[];
  readonly refills: readonly ForecastRefill[];
  /** When the curve first reaches zero: `start` itself when the pool is already spent. */
  readonly lockoutAt: number | null;
  /** Every stretch the curve sits at zero, in order. */
  readonly lockouts: readonly ForecastLockout[];
  /** A pace was known; without one the curve only steps up at refills. */
  readonly paced: boolean;
  /** The pace the curve burns at, × the weekly pace; null with no consumption (Mimic's `pace`). */
  readonly pace: number | null;
  /** The curve at the other pace, when one was given and differs; null otherwise. */
  readonly alt: ForecastAlt | null;
};

type Burn = {
  readonly points: ForecastPoint[];
  readonly refills: ForecastRefill[];
  readonly lockoutAt: number | null;
  readonly lockouts: ForecastLockout[];
};

type Due = Omit<ForecastRefill, "gainPct"> & { readonly share: number };

const rateOf = (pace: number | null): number =>
  pace !== null && pace > 0 ? (pace * 100) / (168 * HOUR_MS) : 0;

/** Each account's window resets inside `(now, end]`, sorted by time: the account's share of the pool comes back at each. */
function refillsDue(accounts: readonly ForecastAccount[], now: number, end: number): Due[] {
  const known = accounts.flatMap((account) => (account.weight === null ? [] : [account.weight]));
  const fallback = known.length === 0 ? 1 : known.reduce((sum, w) => sum + w, 0) / known.length;
  const total = accounts.reduce((sum, account) => sum + (account.weight ?? fallback), 0);
  const due: Due[] = [];
  accounts.forEach((account, place) => {
    if (account.resetsAt === null) {
      return;
    }
    let at = account.resetsAt;
    if (at <= now) {
      at += (Math.floor((now - at) / WEEK_MS) + 1) * WEEK_MS;
    }
    const share = total > 0 ? ((account.weight ?? fallback) / total) * 100 : 0;
    while (at <= end) {
      due.push({ at, account: account.label, accountIndex: account.index ?? place, share });
      at += WEEK_MS;
    }
  });
  return due.sort((a, b) => a.at - b.at || a.account.localeCompare(b.account));
}

/** The pool burning at `rate` (% per ms) from `now` to `end`, stepping up at each refill. */
function burn(input: {
  readonly usedPct: number;
  readonly rate: number;
  readonly due: readonly Due[];
  readonly now: number;
  readonly end: number;
}): Burn {
  const { usedPct, rate, due, now, end } = input;
  let level = 100 - Math.min(Math.max(usedPct, 0), 100);
  let clock = now;
  const points: ForecastPoint[] = [{ at: now, leftPct: level }];
  let lockoutAt: number | null = level <= 0 ? now : null;
  let emptySince: number | null = lockoutAt;
  const lockouts: ForecastLockout[] = [];
  const lift = (to: number): void => {
    if (emptySince !== null && to > emptySince) {
      lockouts.push({ from: emptySince, to });
    }
    emptySince = null;
  };

  const advance = (target: number): void => {
    if (rate > 0 && level > 0) {
      const empties = clock + level / rate;
      if (empties <= target) {
        points.push({ at: empties, leftPct: 0 });
        lockoutAt ??= empties;
        emptySince ??= empties;
        level = 0;
      } else {
        level = Math.max(0, level - rate * (target - clock));
      }
    }
    points.push({ at: target, leftPct: level });
    clock = target;
  };

  const refills: ForecastRefill[] = [];
  for (const refill of due) {
    advance(refill.at);
    const after = Math.min(100, level + refill.share);
    refills.push({
      at: refill.at,
      account: refill.account,
      accountIndex: refill.accountIndex,
      gainPct: after - level,
    });
    level = after;
    points.push({ at: refill.at, leftPct: level });
    if (level > 0) {
      lift(refill.at);
    }
  }
  advance(end);
  lift(end);
  return { points, refills, lockoutAt, lockouts };
}

/**
 * The pool's week from `now`. `pace` is × the weekly pace (`pace.short`); null or 0 draws no consumption. Each refill
 * adds its account's share of the pool, capped at 100%: weights are the plans' Pro units, an unknown one counting as the
 * mean of the known (1 when none is). `altPace`, when it differs from `pace`, draws the same week at that pace too.
 */
export function projectForecast(input: {
  readonly usedPct: number;
  readonly pace: number | null;
  readonly altPace?: number | null;
  readonly accounts: readonly ForecastAccount[];
  readonly now: number;
  readonly horizonMs?: number;
}): Forecast {
  const { usedPct, pace, accounts, now } = input;
  const end = now + (input.horizonMs ?? FORECAST_HORIZON_MS);
  const due = refillsDue(accounts, now, end);
  const main = burn({ usedPct, rate: rateOf(pace), due, now, end });
  const altPace = input.altPace ?? null;
  const other =
    altPace === null || altPace === pace
      ? null
      : burn({ usedPct, rate: rateOf(altPace), due, now, end });
  return {
    start: now,
    end,
    startLeftPct: main.points[0]?.leftPct ?? 0,
    points: main.points,
    refills: main.refills,
    lockoutAt: main.lockoutAt,
    lockouts: main.lockouts,
    paced: rateOf(pace) > 0,
    pace: rateOf(pace) > 0 ? pace : null,
    alt:
      other === null || altPace === null
        ? null
        : { pace: altPace, points: other.points, lockoutAt: other.lockoutAt },
  };
}

/**
 * The forecast of Mimic's status: the pool's used share, the six-hour pace else the whole history's, and each account
 * with a 7-day window (one without is not in the pool). With both paces known and different, the whole history's is
 * the second curve. Null when Mimic reports no usage.
 */
export function forecastOfStatus(status: UsageStatus["status"], now: number): Forecast | null {
  const usage = status?.usage;
  if (usage === undefined || usage === null) {
    return null;
  }
  const { short, long } = usage.pace;
  return projectForecast({
    usedPct: usage.pool.usedPct,
    pace: short ?? long ?? null,
    altPace: short === null || short === undefined ? null : (long ?? null),
    accounts: (usage.accounts ?? []).flatMap((account, index) =>
      account.sevenDay === null
        ? []
        : [
            {
              label: account.label ?? usageCoreText("unnamedAccount"),
              weight: account.weight ?? null,
              resetsAt: account.sevenDay.resetsAt,
              index,
            },
          ],
    ),
    now,
  });
}

/**
 * "Wed 14:00" in the viewer's calendar, the weekday capitalised as a label starts (Mimic's `moment`); `locale` defaults to the
 * page's English, `timeZone` to the viewer's.
 */
export function forecastMoment(
  at: number,
  locale: string = currentLocale(),
  timeZone?: string,
): string {
  const parts = new Intl.DateTimeFormat(locale, {
    weekday: "short",
    hour: "2-digit",
    minute: "2-digit",
    hourCycle: "h23",
    timeZone,
  }).formatToParts(at);
  const part = (type: string) => parts.find((p) => p.type === type)?.value ?? "";
  const weekday = part("weekday");
  return `${weekday.slice(0, 1).toUpperCase()}${weekday.slice(1)} ${part("hour")}:${part("minute")}`;
}

/** The largest of days, hours, minutes the span holds, spoken in one unit: "20 hours". */
function spoken(ms: number, locale: string = currentLocale()): string {
  const minutes = Math.floor(ms / 60_000);
  const [unit, count] =
    minutes >= 1440
      ? (["day", Math.floor(minutes / 1440)] as const)
      : minutes >= 60
        ? (["hour", Math.floor(minutes / 60)] as const)
        : (["minute", minutes] as const);
  return new Intl.NumberFormat(locale, { style: "unit", unit, unitDisplay: "long" }).format(count);
}

/** The screen reader's value: "Pool 20% left, refills Wed 14:00 and Thu 09:00, lockout in 5 days". */
export function forecastSummary(
  forecast: Forecast,
  locale: string = currentLocale(),
  timeZone?: string,
): string {
  const parts = [usageCoreText("poolLeft", { pct: Math.round(forecast.startLeftPct) })];
  if (forecast.refills.length === 0) {
    parts.push(usageCoreText("noRefill"));
  } else {
    const moments = forecast.refills.map((r) => forecastMoment(r.at, locale, timeZone));
    const list = new Intl.ListFormat(locale, { type: "conjunction" }).format(moments);
    parts.push(usageCoreText("refills", { moments: list }));
  }
  if (forecast.lockoutAt !== null) {
    parts.push(
      forecast.lockoutAt <= forecast.start
        ? usageCoreText("poolSpent")
        : usageCoreText("lockoutIn", {
            countdown: spoken(forecast.lockoutAt - forecast.start, locale),
          }),
    );
  } else if (forecast.paced) {
    parts.push(usageCoreText("noLockout"));
  }
  return parts.join(", ");
}
