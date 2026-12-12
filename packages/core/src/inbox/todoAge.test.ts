import type { Todo } from "@overlord/api/client/types.gen";
import { zTodo } from "@overlord/api/client/zod.gen";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { describe, expect, it } from "vitest";
import { dueOf } from "./todoAge";

/** Local noon on 10 June 2026, so a day either side never crosses midnight whatever the timezone. */
const NOW = new Date(2026, 5, 10, 12).getTime();
const HOUR_S = 3600;
const DAY_S = 24 * HOUR_S;
const NOW_S = NOW / 1000;

const OPEN: Todo = {
  ...zTodo.parse(fixture.todos[0]),
  cited_ts: NOW_S - 3 * DAY_S,
  commitment: "made",
};

const dueAt = (due_ts: number | null, over: Partial<Todo> = {}) =>
  dueOf({ ...OPEN, due_ts, ...over }, NOW);

describe("dueOf", () => {
  it("says nothing for a todo that is no commitment, has no deadline or is closed", () => {
    expect(dueAt(NOW_S + DAY_S, { commitment: null })).toBeNull();
    expect(dueAt(null)).toBeNull();
    expect(dueAt(NOW_S - DAY_S, { band: "closed" })).toBeNull();
  });

  it.each([
    [-2 * HOUR_S, { overdue: true, text: "overdue" }],
    [-2 * DAY_S, { overdue: true, text: "overdue 2d" }],
    [2 * HOUR_S, { overdue: false, text: "due today" }],
    [DAY_S, { overdue: false, text: "due tomorrow" }],
    [3 * DAY_S, { overdue: false, text: "due in 3d" }],
  ])("a deadline %i s from now reads %o", (offset, due) => {
    expect(dueAt(NOW_S + offset)).toEqual(due);
  });
});
