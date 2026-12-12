import type { UsageStatus } from "@overlord/api/client/types.gen";
import { describe, expect, it } from "vitest";
import {
  type Forecast,
  type ForecastAccount,
  forecastMoment,
  forecastOfStatus,
  forecastSummary,
  projectForecast,
} from "./forecast";

/** 2026-11-26T10:00:00Z, the instant Mimic's `UsageForecastTests` stand at. */
const NOW = 1_795_687_200_000;
const HOUR = 3_600_000;
const DAY = 24 * HOUR;
const EN = "en-GB";
const UTC = "UTC";

function account(label: string, weight: number | null, resetsIn: number | null): ForecastAccount {
  return { label, weight, resetsAt: resetsIn === null ? null : NOW + resetsIn };
}

function project(used: number, pace: number | null, accounts: ForecastAccount[]) {
  return projectForecast({ usedPct: used, pace, accounts, now: NOW });
}

/** The curve as [hours from now, % left]. */
function shape(forecast: Forecast) {
  return forecast.points.map((p) => [(p.at - NOW) / HOUR, p.leftPct]);
}

describe("the pool's coming week, as Mimic's menu bar draws it", () => {
  it("steps the curve up at a refill inside the week", () => {
    const f = project(50, 0, [account("Work", 1, 2 * DAY), account("Home", 1, null)]);
    expect(shape(f)).toEqual([
      [0, 50],
      [48, 50],
      [48, 100],
      [168, 100],
    ]);
    expect(f.refills).toEqual([
      { at: NOW + 2 * DAY, account: "Work", accountIndex: 0, gainPct: 50 },
    ]);
    expect(f.lockoutAt).toBeNull();
    expect(f.paced).toBe(false);
  });

  it("draws no refill past the week and one exactly at its edge", () => {
    const past = project(50, 0, [account("Work", 1, 8 * DAY)]);
    expect(past.refills).toEqual([]);
    expect(shape(past)).toEqual([
      [0, 50],
      [168, 50],
    ]);
    expect(project(50, 0, [account("Work", 1, 7 * DAY)]).refills.map((r) => r.account)).toEqual([
      "Work",
    ]);
  });

  it("rolls a window that already reset to its next weekly boundary", () => {
    const f = project(50, 0, [account("Work", 1, -DAY)]);
    expect(f.refills.map((r) => r.at)).toEqual([NOW + 6 * DAY]);
  });

  it("caps refills at a full pool and sorts them by time", () => {
    const f = project(80, 0, [account("Big", 3, 3 * DAY), account("Small", 1, DAY)]);
    expect(f.refills.map((r) => r.account)).toEqual(["Small", "Big"]);
    expect(f.refills[0]?.gainPct).toBeCloseTo(25, 9);
    expect(f.refills[1]?.gainPct).toBeCloseTo(55, 9);
    expect(f.points.at(-1)?.leftPct).toBe(100);
  });

  it("counts an unknown weight as the mean of the known ones, 1 when none is known", () => {
    const f = project(100, 0, [account("Known", 3, DAY), account("Guess", null, 2 * DAY)]);
    expect(f.refills.map((r) => r.gainPct)).toEqual([50, 50]);
    const none = project(100, 0, [account("A", null, DAY), account("B", null, null)]);
    expect(none.refills.map((r) => r.gainPct)).toEqual([50]);
  });

  it("keeps the level flat at a zero or missing pace", () => {
    for (const pace of [0, null]) {
      const f = project(60, pace, [account("Work", 1, 2 * DAY)]);
      expect(shape(f)).toEqual([
        [0, 40],
        [48, 40],
        [48, 100],
        [168, 100],
      ]);
      expect(f.lockoutAt).toBeNull();
      expect(f.paced).toBe(false);
    }
  });

  it("spends the whole pool in a week at 1× pace", () => {
    expect(project(0, 1, []).points.at(-1)?.leftPct).toBeCloseTo(0, 9);
    const half = project(0, 0.5, []);
    expect(half.points.at(-1)?.leftPct).toBeCloseTo(50, 9);
    expect(half.lockoutAt).toBeNull();
  });

  it("hits zero at the lockout and stays there until the refill", () => {
    const f = project(80, 1.68, [account("Work", 1, 3 * DAY)]);
    expect(f.lockoutAt).toBe(NOW + 20 * HOUR);
    expect(shape(f)).toEqual([
      [0, 20],
      [20, 0],
      [72, 0],
      [72, 100],
      [168, 4],
    ]);
    expect(f.refills[0]?.gainPct).toBe(100);
    expect(f.lockouts).toEqual([{ from: NOW + 20 * HOUR, to: NOW + 72 * HOUR }]);
    expect(f.paced).toBe(true);
  });

  it("postpones the lockout when a refill comes before the run-out", () => {
    const f = project(70, 1.68, [account("A", 1, 10 * HOUR), account("B", 1, null)]);
    expect(f.lockoutAt).toBe(NOW + 80 * HOUR);
  });

  it("locks out now on a spent pool", () => {
    const f = project(100, 1, [account("Work", 1, 2 * DAY)]);
    expect(f.lockoutAt).toBe(NOW);
    expect(f.lockouts).toEqual([{ from: NOW, to: NOW + 2 * DAY }]);
    expect(f.refills[0]?.gainPct).toBe(100);
  });

  it("clamps a used share outside 0..100", () => {
    expect(project(130, 0, []).startLeftPct).toBe(0);
    expect(project(-5, 0, []).startLeftPct).toBe(100);
  });
});

describe("the forecast's words", () => {
  it("names the refills and the lockout in the summary", () => {
    const f = project(80, 1.68, [account("Work", 1, 28 * HOUR), account("Home", 1, 71 * HOUR)]);
    expect(forecastSummary(f, EN, UTC)).toBe(
      "Pool 20% left, refills Fri 14:00 and Sun 09:00, lockout in 20 hours",
    );
  });

  it("says no refill, and no lockout only when a pace is known", () => {
    expect(forecastSummary(project(50, 0.4, []), EN, UTC)).toBe(
      "Pool 50% left, no refill this week, no lockout",
    );
    expect(forecastSummary(project(50, null, []), EN, UTC)).toBe(
      "Pool 50% left, no refill this week",
    );
  });
});

describe("a moment", () => {
  it("reads as the weekday, capitalised, and the time of the viewer's clock", () => {
    expect(forecastMoment(NOW + DAY, EN, UTC)).toBe("Fri 10:00");
  });
});

function status(
  usage: NonNullable<NonNullable<UsageStatus["status"]>["usage"]>,
): UsageStatus["status"] {
  return { proxyRunning: true, usage };
}

const REPORT: NonNullable<NonNullable<UsageStatus["status"]>["usage"]> = {
  accounts: [
    {
      label: "Work",
      weight: 5,
      sevenDay: { usedPct: 80, resetsAt: NOW + 87_600_000 },
      fiveHour: null,
      stale: false,
      lastError: null,
    },
    {
      label: "Home",
      weight: 1,
      sevenDay: { usedPct: 80, resetsAt: null },
      fiveHour: null,
      stale: false,
      lastError: null,
    },
    { label: "NoWeek", sevenDay: null, fiveHour: null, stale: false, lastError: null },
  ],
  lockout: null,
  pace: { short: 1.68, long: 0.2, sustainable: 1 },
  pool: { usedPct: 80, nextResetAt: null, approx: false, staleSince: null },
  projection: { state: "waiting", usedPctAtReset: null, at: null },
};

describe("the forecast of Mimic's status", () => {
  it("runs at the six-hour pace from each account's window, one without a window left out", () => {
    const f = forecastOfStatus(status(REPORT), NOW);
    expect(f?.refills.map((r) => r.account)).toEqual(["Work"]);
    // The account's place in Mimic's list, not in the forecast's: "NoWeek" is left out but keeps its slot.
    expect(f?.refills[0]?.accountIndex).toBe(0);
    expect(f?.refills[0]?.at).toBe(NOW + 87_600_000);
    expect(f?.lockoutAt).toBe(NOW + 20 * HOUR);
    expect(f?.refills[0]?.gainPct).toBeCloseTo((5 / 6) * 100, 9);
  });

  it("falls back to the whole history's pace while the short one is missing", () => {
    const long = { ...REPORT, pace: { short: null, long: 1.68, sustainable: 1 } };
    expect(forecastOfStatus(status(long), NOW)?.lockoutAt).toBe(NOW + 20 * HOUR);
    const none = { ...REPORT, pace: { short: null, long: null, sustainable: 1 } };
    expect(forecastOfStatus(status(none), NOW)?.lockoutAt).toBeNull();
  });

  it("forecasts flat with equal shares from a Mimic that sends no pace.long and no weights", () => {
    const old = {
      ...REPORT,
      pace: { short: null, sustainable: null },
      accounts: [
        {
          label: "A",
          sevenDay: { usedPct: 20, resetsAt: NOW + 87_600_000 },
          fiveHour: null,
          stale: false,
          lastError: null,
        },
      ],
      pool: { usedPct: 20, nextResetAt: null, approx: false, staleSince: null },
    };
    const f = forecastOfStatus(status(old), NOW);
    expect(f?.paced).toBe(false);
    expect(f?.startLeftPct).toBe(80);
    expect(f?.refills[0]?.gainPct).toBe(20);
  });

  it("has no forecast without a usage block", () => {
    expect(forecastOfStatus(null, NOW)).toBeNull();
    expect(forecastOfStatus({ proxyRunning: true, usage: null }, NOW)).toBeNull();
    expect(forecastOfStatus({ proxyRunning: true }, NOW)).toBeNull();
  });
});

describe("the second curve", () => {
  it("is drawn at the whole history's pace when both paces are known and differ", () => {
    const f = forecastOfStatus(status(REPORT), NOW);
    expect(f?.alt?.pace).toBe(0.2);
    expect(f?.alt?.lockoutAt).toBeNull();
    expect(f?.lockoutAt).toBe(NOW + 20 * HOUR);
    expect(f?.alt?.points.at(-1)?.leftPct).toBeGreaterThan(f?.points.at(-1)?.leftPct ?? 100);
  });

  it("is absent with one pace, or two equal ones", () => {
    const only = { ...REPORT, pace: { short: null, long: 1.68, sustainable: 1 } };
    expect(forecastOfStatus(status(only), NOW)?.alt).toBeNull();
    const same = { ...REPORT, pace: { short: 1, long: 1, sustainable: 1 } };
    expect(forecastOfStatus(status(same), NOW)?.alt).toBeNull();
  });

  it("keeps each refill's account index when an account is left out", () => {
    const skipped = {
      ...REPORT,
      accounts: [
        { label: "NoWeek", sevenDay: null, fiveHour: null, stale: false, lastError: null },
        ...(REPORT.accounts ?? []).slice(0, 1),
      ],
    };
    expect(forecastOfStatus(status(skipped), NOW)?.refills[0]?.accountIndex).toBe(1);
  });
});

describe("the lockouts", () => {
  it("lists each stretch at zero, the last one running to the horizon's end", () => {
    const f = project(80, 1.68, [account("Work", 1, 3 * DAY), account("Home", 1, null)]);
    // Work gives back half the pool, spent again 29 h later.
    expect(f.lockouts).toEqual([
      { from: NOW + 20 * HOUR, to: NOW + 3 * DAY },
      { from: NOW + 3 * DAY + ((50 / 1.68) * 168 * HOUR) / 100, to: NOW + 7 * DAY },
    ]);
  });

  it("has none while the pool holds", () => {
    expect(project(50, 0.4, []).lockouts).toEqual([]);
  });
});
