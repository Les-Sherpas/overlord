import type { ScheduleRow } from "@overlord/api/client/types.gen";
import { scheduleRun, userSchedule } from "@overlord/api/testing/schedules";
import { describe, expect, it } from "vitest";
import { scheduleAttention, scheduleRows } from "./rows";

const cron = (over: Partial<ScheduleRow>): ScheduleRow => ({
  action: "scout.scan",
  args: {},
  created: "2027-01-15T08:00:00Z",
  enabled: true,
  last_run: null,
  last_status: null,
  name: "scout-scan:slack",
  next_run: "2027-01-15T09:00:00Z",
  schedule: "0 * * * *",
  updated: "2027-01-15T08:00:00Z",
  ...over,
});

describe("the Schedules table's rows", () => {
  it("lists the user's schedules first and leaves a user cron row to the user's list", () => {
    const rows = scheduleRows(
      [
        cron({ name: "mine", action: "schedule.dispatch" }),
        cron({ name: "backup", action: "backup.run" }),
      ],
      [userSchedule({ name: "mine", title: "Morning digest" })],
    );
    expect(rows.map((r) => [r.kind, r.id, r.label])).toEqual([
      ["user", "user:mine", "Morning digest"],
      ["system", "system:backup", "backup"],
    ]);
  });

  it("still lists the system rows while the user's schedules are unread", () => {
    expect(scheduleRows([cron({})], []).map((r) => r.id)).toEqual(["system:scout-scan:slack"]);
    expect(scheduleRows(null, [])).toEqual([]);
  });

  it("tags a paused schedule, and an agent's proposal as to enable whatever its enabled flag", () => {
    const [paused, proposal] = scheduleRows(null, [
      userSchedule({ enabled: false, name: "a", title: "A" }),
      userSchedule({ enabled: false, name: "b", proposed_by: "w1", title: "B" }),
    ]);
    expect([paused?.state, proposal?.state]).toEqual(["paused", "to-enable"]);
    expect(paused?.next).toBeNull();
  });

  it("reads a user schedule's last run off its newest run, a failed one with its error", () => {
    const [row] = scheduleRows(null, [
      userSchedule({
        name: "a",
        runs: [
          scheduleRun({
            at: "2027-01-15T07:00:00Z",
            error: "no worker free",
            id: 2,
            status: "failed",
          }),
          scheduleRun({ at: "2027-01-14T07:00:00Z", id: 1, ticket: "digest-20270114-0700" }),
        ],
        title: "A",
      }),
    ]);
    expect(row?.last).toMatchObject({ error: "no worker free", failed: true, status: "failed" });
  });

  it("calls a failed last run an attention row in either group, and a proposal an info one", () => {
    const [failed, proposal, fine, system] = scheduleRows(
      [cron({ last_status: "error" })],
      [
        userSchedule({
          name: "a",
          runs: [scheduleRun({ at: "2027-01-15T07:00:00Z", id: 1, status: "failed" })],
          title: "A",
        }),
        userSchedule({ enabled: false, name: "b", proposed_by: "w1", title: "B" }),
        userSchedule({ name: "c", title: "C" }),
      ],
    );
    expect([failed, proposal, fine, system].map((r) => r && scheduleAttention(r))).toEqual([
      "destructive",
      "info",
      undefined,
      "destructive",
    ]);
  });
});
