import type { HistoryEntry } from "@overlord/api/history/api";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  blockSpan,
  clockOf,
  dayLabel,
  dayOf,
  freshEntries,
  historyDays,
  kindLabel,
  markerTone,
  milestoneCount,
  prOf,
  progressDelta,
  summaryPatch,
} from "./history";

const NOW = Date.parse("2026-12-08T17:00:00Z");

afterEach(() => {
  vi.unstubAllEnvs();
});

function entry(partial: Partial<HistoryEntry> & Pick<HistoryEntry, "id">): HistoryEntry {
  return {
    at: "2026-12-08T16:00:00Z",
    kind: "note",
    text: "did a thing",
    tier: "milestone",
    ...partial,
  };
}

describe("historyDays", () => {
  it("groups the entries by day, newest day first, each day's rows newest first", () => {
    const days = historyDays([
      entry({ at: "2026-12-08T16:00:00Z", id: 3 }),
      entry({ at: "2026-12-07T10:00:00Z", id: 2 }),
      entry({ at: "2026-12-07T09:00:00Z", id: 1 }),
    ]);
    expect(days.map((d) => d.day)).toEqual(["2026-12-08", "2026-12-07"]);
    expect(days[1]?.rows.map((r) => r.key)).toEqual(["e:2", "e:1"]);
  });

  it("folds contiguous routine entries between milestones into one row", () => {
    const note = entry({ at: "2026-12-08T16:03:00Z", id: 4 });
    const first = entry({
      at: "2026-12-08T16:01:00Z",
      id: 3,
      kind: "merge_ticket",
      tier: "routine",
    });
    const second = entry({
      at: "2026-12-08T15:58:00Z",
      id: 2,
      kind: "dispatched",
      tier: "routine",
    });
    const created = entry({ at: "2026-12-08T15:00:00Z", id: 1, kind: "created" });
    const rows = historyDays([note, first, second, created])[0]?.rows ?? [];
    expect(rows.map((r) => r.kind)).toEqual(["entry", "run", "entry"]);
    const run = rows[1];
    if (run?.kind !== "run") {
      throw new Error("no run");
    }
    expect(run.entries.map((e) => e.id)).toEqual([3, 2]);
    // It names what it holds and its span, oldest first, in the reader's clock time.
    expect(run.kinds).toBe("Started, Merge ticket");
    expect(run.span).toBe(`${clockOf(second.at)}–${clockOf(first.at)}`);
  });

  it.each([
    { kept: [8, 7], state: "still present" },
    { kept: [9, 8], state: "clipped" },
  ])("gives a split run's existing key to only one part when its anchor is $state", ({ kept }) => {
    const routine = (id: number) => entry({ id, tier: "routine" });
    const first = historyDays([routine(8), routine(7)]);
    const older = [routine(5), routine(4)];
    const extended = historyDays([routine(8), routine(7), ...older], first);
    const split = historyDays([...kept.map(routine), entry({ id: 6 }), ...older], extended);
    const runs = split[0]?.rows.filter((row) => row.kind === "run");
    expect(runs?.map((row) => row.entries.map(({ id }) => id))).toEqual([kept, [5, 4]]);
    expect(runs?.map((row) => row.key)).toEqual([7, 4]);
  });

  it("draws a lone routine entry on its own, and never folds a run across a day", () => {
    const rows = historyDays([entry({ id: 2, tier: "routine" }), entry({ id: 1 })])[0]?.rows;
    expect(rows?.map((r) => r.kind)).toEqual(["entry", "entry"]);
    const split = historyDays([
      entry({ at: "2026-12-08T09:00:00Z", id: 2, tier: "routine" }),
      entry({ at: "2026-12-07T09:00:00Z", id: 1, tier: "routine" }),
    ]);
    expect(split.map((d) => d.rows.map((r) => r.kind))).toEqual([["entry"], ["entry"]]);
  });
});

describe("blockSpan", () => {
  const blocked = entry({
    at: "2026-12-08T16:01:47Z",
    data: { on: "the main session" },
    id: 5,
    kind: "blocked",
    text: "Waiting on the main session.",
  });

  it("reads from the block to the release that answered it", () => {
    const released = entry({
      at: "2026-12-08T16:02:35Z",
      data: { on: "the main session" },
      id: 4,
      kind: "unblocked",
      text: "No longer waiting on the main session: FizzyMeitner answered.",
      tier: "routine",
    });
    expect(blockSpan(blocked, [released, blocked], NOW)).toBe("48s");
  });

  it("takes the first release after the block, not a later block's", () => {
    const firstRelease = entry({
      at: "2026-12-08T16:06:47Z",
      data: { on: "the main session" },
      id: 6,
      kind: "unblocked",
      text: "No longer waiting on the main session.",
      tier: "routine",
    });
    const laterBlock = { ...blocked, at: "2026-12-08T17:00:00Z", id: 7 };
    const laterRelease = { ...firstRelease, at: "2026-12-08T18:00:00Z", id: 8 };
    expect(blockSpan(blocked, [laterRelease, laterBlock, firstRelease, blocked], NOW)).toBe("5m");
  });

  it("runs to now while nothing released it, and is empty for other entries", () => {
    expect(blockSpan(blocked, [blocked], Date.parse("2026-12-08T16:11:47Z"))).toBe("10m");
    expect(blockSpan({ ...blocked, kind: "note" }, [blocked], NOW)).toBe("");
  });
});

describe("freshEntries", () => {
  it("counts only entries newer than the newest one seen, never an older page read at the end", () => {
    const live = entry({ id: 30 });
    const older = entry({ at: "2026-12-01T09:00:00Z", id: 3 });
    expect(freshEntries([live, entry({ id: 20 }), older], 20)).toEqual([live]);
    expect(freshEntries([live], null)).toEqual([]);
  });
});

describe("summary revisions", () => {
  const summary = entry({
    data: {
      patch: { add: ["Data intact."], del: ["Cutover started."] },
      progress: [0.94, 0.99],
    },
    id: 9,
    kind: "summary",
  });

  it("reads a revision's patch and its progress move", () => {
    expect(summaryPatch(summary)).toEqual({
      add: ["Data intact."],
      del: ["Cutover started."],
      progress: [0.94, 0.99],
    });
    expect(progressDelta(summary)).toBe("94% → 99%");
    expect(progressDelta(entry({ id: 1 }))).toBe("");
  });

  it("reads no patch from data that does not carry one", () => {
    expect(summaryPatch({ ...summary, data: { progress: [1] } })).toBeNull();
    expect(summaryPatch({ ...summary, data: null })).toBeNull();
  });
});

describe("what an entry says about itself", () => {
  it("names its pull request only when it has one", () => {
    expect(prOf(entry({ data: { pr: 593, repo: "acme/infra" }, id: 1 }))).toEqual({
      pr: 593,
      repo: "acme/infra",
    });
    expect(prOf(entry({ id: 1 }))).toBeNull();
  });

  it("tones a block as a warning and a merge as done", () => {
    expect(markerTone(entry({ id: 1, kind: "blocked" }))).toBe("warn");
    expect(markerTone(entry({ id: 1, kind: "pr_merged" }))).toBe("ok");
    expect(
      markerTone(entry({ id: 1, kind: "merge_ticket", text: "Merge ticket for x revoked." })),
    ).toBe("warn");
    expect(markerTone(entry({ id: 1, kind: "note" }))).toBe("neutral");
  });

  it("writes a known kind's word and keeps an unknown one as it came", () => {
    expect(kindLabel("summary")).toBe("Summary revised");
    expect(kindLabel("invented_kind")).toBe("invented_kind");
  });

  it("groups by the reader's calendar day and names it", () => {
    const at = "2026-12-08T16:30:00Z";
    expect(dayOf(at)).toBe(dayOf(new Date(at).toISOString()));
    expect(dayLabel(dayOf(new Date(NOW).toISOString()), NOW)).toMatch(/^Today, /u);
    expect(dayLabel("2026-12-07", NOW)).toMatch(/^Yesterday, /u);
    expect(dayLabel("2026-12-06", NOW)).not.toMatch(/^(Today|Yesterday)/u);
  });

  it.each([
    {
      change: "forward",
      now: "2027-03-15T00:30:00-04:00",
      labels: [
        ["2027-03-15", "Today, Mon, Mar 15"],
        ["2027-03-14", "Yesterday, Sun, Mar 14"],
        ["2027-03-13", "Sat, Mar 13"],
      ],
    },
    {
      change: "back",
      now: "2027-11-07T23:30:00-05:00",
      labels: [
        ["2027-11-07", "Today, Sun, Nov 7"],
        ["2027-11-06", "Yesterday, Sat, Nov 6"],
        ["2027-11-05", "Fri, Nov 5"],
      ],
    },
  ] as const)("names the previous date when clocks go $change", ({ now, labels }) => {
    vi.stubEnv("TZ", "America/New_York");
    expect(labels.map(([day]) => dayLabel(day, Date.parse(now)))).toEqual(
      labels.map(([, label]) => label),
    );
  });

  it("counts the milestones it was given", () => {
    expect(milestoneCount([entry({ id: 1 }), entry({ id: 2, tier: "routine" })])).toBe(1);
  });
});
