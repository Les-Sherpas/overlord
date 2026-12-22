import { describe, expect, it } from "vitest";
import { checkSchedule, describeSchedule, formatRun, nextRuns } from "./cron";

// Tue 2026-12-08 12:00 in Paris (UTC+1).
const NOW = Date.parse("2026-12-08T11:00:00Z");

describe("describeSchedule", () => {
  it.each([
    ["* * * * *", "Every minute"],
    ["*/5 * * * *", "Every 5 minutes"],
    ["*/45 * * * *", "Every hour at :00 and :45"],
    ["*/22 * * * *", "Every hour at :00, :22 and :44"],
    ["*/59 * * * *", "Every hour at :00 and :59"],
    ["0 * * * *", "Every hour"],
    ["7 * * * *", "Every hour at :07"],
    ["17 4 * * *", "Every day at 04:17"],
    ["30 9 * * 1-5", "Every weekday at 09:30"],
    ["0 9 * * 1", "Every Monday at 09:00"],
    ["0 9 * * 1,3,5", "Every Monday, Wednesday and Friday at 09:00"],
    ["0 9 * * 0,6", "Every Sunday and Saturday at 09:00"],
    ["0 9 * * 7", "Every Sunday at 09:00"],
    ["0 9 * * 0-6", "Every day at 09:00"],
    ["0 9 1 * *", "On the 1st of every month at 09:00"],
    ["0 9 22 * *", "On the 22nd of every month at 09:00"],
    ["  0 9 * * *  ", "Every day at 09:00"],
  ])("words %j as %j", (schedule, words) => {
    expect(describeSchedule(schedule)).toBe(words);
  });

  it("words what the builder has no sentence for, on a 24-hour clock", () => {
    expect(describeSchedule("0 */6 * * *")).toBe("Every 6 hours");
    expect(describeSchedule("20 */2 * * *")).toBe("Every 2 hours at :20");
    expect(describeSchedule("0 9 * * mon")).toBe("At 09:00, only on Monday");
    expect(describeSchedule("0 9 15 6 *")).toBe("At 09:00, on day 15 of the month, only in June");
    expect(describeSchedule("0 0 L * *")).toBe("At 00:00, on the last day of the month");
    expect(describeSchedule("0 17 * * 1-5; 0 9 * * mon")).toBe(
      "Every weekday at 17:00; At 09:00, only on Monday",
    );
  });

  it("has no words for a schedule the daemon would refuse", () => {
    expect(describeSchedule("")).toBeNull();
    expect(describeSchedule("0 9 * *")).toBeNull();
    expect(describeSchedule("61 * * * *")).toBeNull();
    expect(describeSchedule("*/0 * * * *")).toBeNull();
  });
});

describe("checkSchedule", () => {
  it.each([
    "* * * * *",
    "17 4 * * *",
    "0 9 * * mon",
    "0 0 L * *",
    "0 9 * * 5#2",
    "0 8-21 * * *; 0 0,3,6 * * *",
    "0 0 31 2 *",
  ])("takes %j, as the daemon does", (schedule) => {
    expect(checkSchedule(schedule)).toBeNull();
  });

  it.each([
    ["", "Enter a schedule"],
    [" ; ;", "Enter a schedule"],
    ["* * * *", "has 4 fields"],
    ["* * * * * *", "has 6 fields"],
    ["61 * * * *", "minute"],
    ["0 0 * * 8", "weekday"],
    ["*/0 * * * *", "stepping"],
    ["5-1 * * * *", "larger"],
    ["0 9 * * *; nope", "has 1 field"],
  ])("refuses %j and says why", (schedule, why) => {
    expect(checkSchedule(schedule)).toContain(why);
  });
});

describe("nextRuns", () => {
  const iso = (runs: number[]) => runs.map((ms) => new Date(ms).toISOString());

  it("lists the fire times after `from`, on the Paris clock", () => {
    expect(iso(nextRuns("17 4 * * *", NOW, 3))).toEqual([
      "2026-12-09T03:17:00.000Z",
      "2026-12-10T03:17:00.000Z",
      "2026-12-11T03:17:00.000Z",
    ]);
  });

  it("follows the clock change: the same wall time is an hour earlier in UTC once summer time starts", () => {
    expect(iso(nextRuns("17 4 * * *", Date.parse("2027-03-27T12:00:00Z"), 3))).toEqual([
      "2027-03-28T02:17:00.000Z",
      "2027-03-29T02:17:00.000Z",
      "2027-03-30T02:17:00.000Z",
    ]);
  });

  it("merges the expressions of a schedule, earliest first, once each", () => {
    expect(iso(nextRuns("0 14 * * *; 0 13 * * *; 0 13 * * *", NOW, 3))).toEqual([
      "2026-12-08T12:00:00.000Z",
      "2026-12-08T13:00:00.000Z",
      "2026-12-09T12:00:00.000Z",
    ]);
  });

  it("joins the day of the month and the weekday with AND, as the daemon does", () => {
    // The first Monday that is also the 1st of a month: Feb 2027, not every Monday and not every 1st.
    expect(iso(nextRuns("0 9 1 * 1", NOW, 2))).toEqual([
      "2027-02-01T08:00:00.000Z",
      "2027-03-01T08:00:00.000Z",
    ]);
  });

  it("has no fire time for a date that never happens or a schedule that is refused", () => {
    expect(nextRuns("0 0 31 2 *", NOW, 5)).toEqual([]);
    expect(nextRuns("nope", NOW, 5)).toEqual([]);
  });
});

describe("formatRun", () => {
  it("names today and tomorrow, then the weekday and date, always on the Paris clock", () => {
    // 2026-12-08 12:00 Paris.
    expect(formatRun(Date.parse("2026-12-08T22:30:00Z"), NOW)).toBe("today 23:30");
    expect(formatRun(Date.parse("2026-12-09T03:17:00Z"), NOW)).toBe("tomorrow 04:17");
    expect(formatRun(Date.parse("2026-12-11T03:17:00Z"), NOW)).toBe("Fri 11 Dec, 04:17");
  });

  it("puts an instant after Paris midnight on the next day even while UTC is still on this one", () => {
    expect(formatRun(Date.parse("2026-12-08T23:30:00Z"), NOW)).toBe("tomorrow 00:30");
  });

  it.each([
    ["2026-03-28T22:30:00Z", "2026-03-29T21:30:00Z", "tomorrow 23:30"],
    ["2026-03-28T22:30:00Z", "2026-03-29T22:30:00Z", "Mon 30 Mar, 00:30"],
    ["2026-10-24T22:30:00Z", "2026-10-25T23:30:00Z", "tomorrow 00:30"],
    ["2026-12-31T23:00:00+01:00", "2027-01-01T04:17:00+01:00", "tomorrow 04:17"],
  ])("labels %s to %s by the Paris calendar", (now, run, label) => {
    expect(formatRun(Date.parse(run), Date.parse(now))).toBe(label);
  });
});
