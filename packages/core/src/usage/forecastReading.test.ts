import type { UsageStatus } from "@overlord/api/client/types.gen";
import { describe, expect, it } from "vitest";
import { type ForecastAccount, forecastOfStatus, projectForecast } from "./forecast";
import {
  forecastAt,
  forecastDays,
  forecastReadout,
  groupRefills,
  jumpCursor,
  snapCursor,
  stepCursor,
} from "./forecastReading";

/** 2026-11-26T10:00:00Z, a Thursday. */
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

describe("reading the week at an instant", () => {
  const f = project(80, 1.68, [account("Work", 1, 3 * DAY)]);

  it("interpolates the curve and counts down to the lockout", () => {
    const reading = forecastAt(f, NOW + 10 * HOUR);
    expect(reading.leftPct).toBeCloseTo(10, 9);
    expect(reading.locked).toBe(false);
    expect(reading.until).toBe(NOW + 20 * HOUR);
    expect(reading.refills).toEqual([]);
  });

  it("says when a locked pool refills, and null when no refill does", () => {
    const locked = forecastAt(f, NOW + 30 * HOUR);
    expect(locked).toMatchObject({ leftPct: 0, locked: true, until: NOW + 3 * DAY });
    const open = project(80, 1.68, []);
    expect(forecastAt(open, NOW + 30 * HOUR)).toMatchObject({ locked: true, until: null });
  });

  it("reads a refill's instant after it, with the refill named", () => {
    const reading = forecastAt(f, NOW + 3 * DAY);
    expect(reading.leftPct).toBe(100);
    expect(reading.locked).toBe(false);
    expect(reading.refills.map((r) => r.account)).toEqual(["Work"]);
  });

  it("reports a recovery at the horizon end, but not a lockout merely truncated there", () => {
    const recovered = project(100, 0, [account("Work", 1, 7 * DAY)]);
    const before = forecastAt(recovered, recovered.end - HOUR);
    expect(before).toMatchObject({ locked: true, until: recovered.end });
    expect(forecastReadout(recovered, before, EN, UTC).lock).toBe("locked until Thu 10:00");
    expect(jumpCursor(recovered, null, 1)).toBe(recovered.end);
    expect(forecastAt(recovered, recovered.end)).toMatchObject({
      leftPct: 100,
      locked: false,
      until: null,
    });

    const truncated = project(100, 0, []);
    expect(forecastAt(truncated, truncated.end - HOUR).until).toBeNull();
    expect(jumpCursor(truncated, null, 1)).toBeNull();
  });

  it("reports depletion exactly at the horizon end even without a lockout interval", () => {
    const depleted = project(0, 1, []);
    const before = forecastAt(depleted, depleted.end - HOUR);
    expect(before).toMatchObject({ locked: false, until: depleted.end });
    expect(forecastReadout(depleted, before, EN, UTC).lock).toBe("lockout in 1h 0m");
    expect(jumpCursor(depleted, null, 1)).toBe(depleted.end);
    const atEnd = forecastAt(depleted, depleted.end);
    expect(atEnd).toMatchObject({ leftPct: 0, locked: true, until: null });
    expect(forecastReadout(depleted, atEnd, EN, UTC).lock).toBe("lockout starts here");
  });

  it("clamps into the horizon and reads the second curve beside the first", () => {
    const two = forecastOfStatus(status(REPORT), NOW);
    expect(two && forecastAt(two, NOW - DAY).at).toBe(NOW);
    expect(two && forecastAt(two, NOW + 30 * DAY).at).toBe(NOW + 7 * DAY);
    const mid = two && forecastAt(two, NOW + 10 * HOUR);
    expect(mid?.altLeftPct).toBeCloseTo(20 - (10 * (0.2 * 100)) / 168, 9);
  });

  it("speaks the readout as the chart shows it", () => {
    const now = forecastReadout(f, forecastAt(f, NOW), EN, UTC);
    expect(now).toMatchObject({ when: "Now", left: "20% left", refill: null, locked: false });
    expect(now.lock).toBe("lockout in 20h 0m");
    const refill = forecastReadout(f, forecastAt(f, NOW + 3 * DAY), EN, UTC);
    expect(refill.spoken).toBe("Sun 10:00, 100% left, Work refills +100%");
    const locked = forecastReadout(f, forecastAt(f, NOW + 30 * HOUR), EN, UTC);
    expect(locked.lock).toBe("locked until Sun 10:00");
    expect(locked.locked).toBe(true);
    const rest = project(80, 1.68, []);
    expect(forecastReadout(rest, forecastAt(rest, NOW + 30 * HOUR)).lock).toBe(
      "locked for the rest of the week",
    );
  });

  it("names several accounts refilling together by their number", () => {
    const many = project(90, 0, [account("A", 1, DAY), account("B", 1, DAY), account("C", 1, DAY)]);
    const at = forecastAt(many, NOW + DAY);
    expect(forecastReadout(many, at, EN, UTC).refill).toBe("3 accounts refill +90%");
    const pair = project(90, 0, [account("A", 1, DAY), account("B", 1, DAY)]);
    expect(forecastReadout(pair, forecastAt(pair, NOW + DAY), EN, UTC).refill).toBe(
      "A and B refill +90%",
    );
    const full = project(0, 0, [account("A", 1, DAY)]);
    expect(forecastReadout(full, forecastAt(full, NOW + DAY), EN, UTC).refill).toBe(
      "A refills (pool already full)",
    );
  });
});

describe("moving the cursor", () => {
  const f = project(80, 1.68, [account("Work", 1, 3 * DAY)]);
  const wholeHour = (at: number) => new Date(at).getMinutes() === 0;

  it("snaps to an event within the tolerance, to now at the left edge, else to the hour", () => {
    expect(snapCursor(f, NOW + 3 * DAY + 20 * 60_000, HOUR)).toBe(NOW + 3 * DAY);
    expect(snapCursor(f, NOW + 5 * 60_000, HOUR)).toBe(NOW);
    const away = snapCursor(f, NOW + 40 * HOUR + 17 * 60_000, 60_000);
    expect(wholeHour(away)).toBe(true);
    expect(Math.abs(away - (NOW + 40 * HOUR + 17 * 60_000))).toBeLessThanOrEqual(HOUR / 2);
    expect(snapCursor(f, NOW - DAY, 0)).toBe(NOW);
    expect(snapCursor(f, NOW + 30 * DAY, 0)).toBe(NOW + 7 * DAY);
  });

  it("steps by whole hours of the viewer's clock, from now onto the next one", () => {
    const first = stepCursor(f, null, HOUR);
    expect(wholeHour(first)).toBe(true);
    expect(first - NOW).toBeGreaterThan(0);
    expect(first - NOW).toBeLessThanOrEqual(HOUR);
    expect(stepCursor(f, first, HOUR)).toBe(first + HOUR);
    expect(stepCursor(f, first, -HOUR)).toBe(Math.max(NOW, first - HOUR));
    expect(stepCursor(f, null, -HOUR)).toBe(NOW);
    expect(stepCursor(f, NOW + 7 * DAY - 10 * 60_000, 6 * HOUR)).toBe(NOW + 7 * DAY);
  });

  it("hops between events, back to now past the first, and stops at the ends", () => {
    expect(jumpCursor(f, null, 1)).toBe(NOW + 20 * HOUR);
    expect(jumpCursor(f, NOW + 20 * HOUR, 1)).toBe(NOW + 3 * DAY);
    expect(jumpCursor(f, NOW + 3 * DAY, -1)).toBe(NOW + 20 * HOUR);
    expect(jumpCursor(f, NOW + 20 * HOUR, -1)).toBe(NOW);
    expect(jumpCursor(f, null, -1)).toBeNull();
    expect(jumpCursor(f, NOW + 6.9 * DAY, 1)).toBeNull();
  });
});

describe("the chart's furniture", () => {
  it("puts a tick at each local midnight inside the week", () => {
    const days = forecastDays(project(50, 0, []));
    expect(days.length).toBeGreaterThanOrEqual(6);
    expect(days.length).toBeLessThanOrEqual(7);
    for (const at of days) {
      expect(new Date(at).getHours()).toBe(0);
      expect(at).toBeGreaterThan(NOW);
      expect(at).toBeLessThan(NOW + 7 * DAY);
    }
    expect(days.map((at) => at - (days[0] ?? 0))).toEqual(
      days.map((_, i) => (days[i] ?? 0) - (days[0] ?? 0)),
    );
  });

  it("groups refills that lie close together and adds up what they give back", () => {
    const f = project(90, 0, [
      account("A", 1, DAY),
      account("B", 1, DAY + HOUR),
      account("C", 1, 3 * DAY),
    ]);
    const groups = groupRefills(f.refills, 2 * HOUR);
    expect(groups.map((g) => g.refills.map((r) => r.account))).toEqual([["A", "B"], ["C"]]);
    expect(groups[0]?.gainPct).toBeCloseTo(
      (f.refills[0]?.gainPct ?? 0) + (f.refills[1]?.gainPct ?? 0),
      9,
    );
    expect(groupRefills(f.refills, HOUR).map((g) => g.refills.length)).toEqual([1, 1, 1]);
  });
});
