import type { WatcherOut } from "@overlord/api/client/types.gen";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { snapshotOf } from "@overlord/api/testing/snapshot";
import { describe, expect, it } from "vitest";
import { clockTime } from "../time";
import {
  roleRows,
  type WatcherLine,
  type WatcherState,
  watcherLines,
  watcherState,
  watchersSummary,
} from "./rows";

/** 2027-01-15T08:00:30Z, half a minute after the fixture's tickets were made. */
const NOW = 1_800_000_030_000;
const VOCAB = snapshotOf(fixture).vocab;

function watcher(over: Partial<WatcherOut>): WatcherOut {
  return { error: null, held: false, last_ok: null, stale: false, state: null, ...over };
}

function line(state: WatcherState, lastOk: number | null = null): WatcherLine {
  return { error: null, lastOk, slug: state, state, title: state };
}

function summary(lines: WatcherLine[], enabled = true): string {
  return watchersSummary({ enabled, lines, model: "m" }, VOCAB, NOW);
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

describe("the watchers' summary", () => {
  it("says off while they are switched off, whatever the lines", () => {
    expect(summary([line("failing")], false)).toBe("off");
  });

  it("says there is nothing to watch with no open ticket", () => {
    expect(summary([])).toBe("no open tasks to watch");
  });

  it("says all ok, and a lone one without `all`", () => {
    expect(summary([line("ok"), line("ok")])).toBe("2 watchers, all ok");
    expect(summary([line("ok")])).toBe("1 watcher, ok");
  });

  it("says since when they all fail: the newest success among them", () => {
    const newest = Date.parse("2027-01-15T07:08:00Z");
    expect(
      summary([
        line("failing", Date.parse("2027-01-15T06:00:00Z")),
        line("failing", newest),
        line("failing"),
      ]),
    ).toBe(`3 watchers, all failing since ${clockTime(newest)}`);
  });

  it("says for how long past a day, and that none succeeded when none ever did", () => {
    expect(summary([line("failing", NOW - 2 * 86_400_000)])).toBe("1 watcher, failing for 2d");
    expect(summary([line("failing"), line("failing")])).toBe(
      "2 watchers, all failing, none has succeeded yet",
    );
  });

  it("counts a mix by state, worst first", () => {
    expect(
      summary([line("ok"), line("new"), line("held"), line("stale"), line("failing"), line("ok")]),
    ).toBe("6 watchers: 1 failing, 1 stale, 1 held, 1 not run yet, 2 ok");
  });
});

describe("the watchers' row on Roles & jobs", () => {
  it("carries the model the watchers call and a line per open ticket", () => {
    const row = roleRows(snapshotOf(fixture)).find((r) => r.kind === "watcher");
    expect(row?.name).toBe("Watchers");
    expect(row?.running).toBe(false);
    expect(row?.watchers?.model).toBe("mimic/claude-sonnet-5-5:low");
    expect(row?.watchers?.lines.map((l) => l.slug)).toEqual(["cache-bust", "fix-login"]);
  });

  it("is no role while switched off with no ticket showing a state, and stays while one does", () => {
    const status = { ...fixture.status, watchers: { ...fixture.status.watchers, enabled: false } };
    const unwatched = fixture.table.subjects.map(({ watcher: _, ...t }) => t);
    const none = roleRows(
      snapshotOf({ ...fixture, status, table: { ...fixture.table, subjects: unwatched } }),
    );
    expect(none.some((r) => r.kind === "watcher")).toBe(false);
    const kept = roleRows(snapshotOf({ ...fixture, status }));
    expect(kept.find((r) => r.kind === "watcher")?.watchers?.enabled).toBe(false);
  });
});

/** The fixture with the workspace's sweeper session in `status`. */
function withSweeper(status: string) {
  return snapshotOf({
    ...fixture,
    status: {
      ...fixture.status,
      sessions: [
        ...fixture.status.sessions,
        { ...fixture.status.sessions[0], name: "Sweep", profile: "sweeper", status },
      ],
    },
  });
}

describe("the sweeper's row on Roles & jobs", () => {
  it("is its own kind, running and going through Keep in mind while in a turn", () => {
    const row = roleRows(withSweeper("working")).find((r) => r.name === "Sweep");
    expect(row?.kind).toBe("sweeper");
    expect(row?.running).toBe(true);
    expect(row?.session?.doing).toBe("going through Keep in mind");
  });

  it("waits for its schedule between runs, never counted as a reviewer", () => {
    const rows = roleRows(withSweeper("idle"));
    const row = rows.find((r) => r.name === "Sweep");
    expect(row?.running).toBe(false);
    expect(row?.session?.doing).toMatch(/runs on its schedule$/u);
    expect(rows.filter((r) => r.kind === "reviewer").map((r) => r.name)).not.toContain("Sweep");
  });
});
