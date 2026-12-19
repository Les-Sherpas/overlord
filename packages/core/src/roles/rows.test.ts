import type { WatcherOut } from "@overlord/api/client/types.gen";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { snapshotOf } from "@overlord/api/testing/snapshot";
import { describe, expect, it } from "vitest";
import {
  roleRows,
  watcherLines,
  watcherState,
} from "./rows";

function watcher(over: Partial<WatcherOut>): WatcherOut {
  return { error: null, held: false, last_ok: null, stale: false, state: null, ...over };
}

describe("a ticket watcher's state", () => {
  const failed = { error: "Mimic answered 500 api_error: internal error" };
  it.each([
    { expected: "held", over: { ...failed, held: true, stale: true }, why: "held wins" },
    { expected: "failing", over: { ...failed, stale: true }, why: "a failure beats stale" },
    { expected: "stale", over: { last_ok: "2027-01-15T07:00:00Z", stale: true }, why: "stale" },
    { expected: "new", over: {}, why: "never ran" },
    { expected: "ok", over: { last_ok: "2027-01-15T07:59:00Z" }, why: "a clean read" },
  ] as const)("reads $expected: $why", ({ over, expected }) => {
    expect(watcherState(watcher(over))).toBe(expected);
  });
});

describe("the watchers' lines", () => {
  it("lists each open ticket's watcher worst first with its error verbatim, leaving out closed and unwatched tickets", () => {
    expect(watcherLines(snapshotOf(fixture))).toEqual([
      {
        error: "the model run failed (exit 2): 429 overloaded",
        lastOk: Date.parse("2027-01-15T07:40:00Z"),
        slug: "cache-bust",
        state: "failing",
        title: "Bust the asset cache",
      },
      {
        error: null,
        lastOk: Date.parse("2027-01-15T07:59:40Z"),
        slug: "fix-login",
        state: "ok",
        title: "Fix the login redirect",
      },
    ]);
  });
});

describe("the watchers' rows on Roles & jobs", () => {
  it("draws one row per open ticket's watcher, worst first, named by its ticket with the watchers' model", () => {
    const rows = roleRows(snapshotOf(fixture)).filter((r) => r.kind === "watcher");
    expect(rows.map((r) => [r.id, r.name, r.watcher?.line.state, r.watcher?.model])).toEqual([
      ["watcher:cache-bust", "Bust the asset cache", "failing", "mimic/claude-sonnet-5-5:low"],
      ["watcher:fix-login", "Fix the login redirect", "ok", "mimic/claude-sonnet-5-5:low"],
    ]);
    expect(rows.every((r) => !r.running && r.session === null && r.run === null)).toBe(true);
    const others = roleRows(snapshotOf(fixture)).filter((r) => r.kind !== "watcher");
    expect(others.some((r) => r.watcher !== null)).toBe(false);
  });

  it("is no role while no ticket shows a state, and keeps each row, marked off, while switched off", () => {
    const status = { ...fixture.status, watchers: { ...fixture.status.watchers, enabled: false } };
    const unwatched = fixture.table.subjects.map(({ watcher: _, ...t }) => t);
    const none = roleRows(
      snapshotOf({ ...fixture, status, table: { ...fixture.table, subjects: unwatched } }),
    );
    expect(none.some((r) => r.kind === "watcher")).toBe(false);
    const kept = roleRows(snapshotOf({ ...fixture, status })).filter((r) => r.kind === "watcher");
    expect(kept.map((r) => r.watcher?.enabled)).toEqual([false, false]);
  });
});
