import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { snapshotOf } from "@overlord/api/testing/snapshot";
import { afterEach, describe, expect, it, vi } from "vitest";
import { type CardSources, dashboardCards } from "./cards";
import { inQueue, lastSevenDays, mergeMix, openCount, taskMix } from "./metrics";

const NOW = Date.parse("2027-01-15T12:00:00");
const SNAPSHOT = snapshotOf(fixture);

afterEach(() => {
  vi.unstubAllEnvs();
});

function withSubjects(subjects: { created: string | null; closed: string | null }[]) {
  const base = SNAPSHOT.table.subjects[0];
  if (base === undefined) {
    throw new Error("the fixture has a ticket");
  }
  return {
    ...SNAPSHOT,
    table: {
      ...SNAPSHOT.table,
      subjects: subjects.map((s, i) => ({ ...base, ...s, slug: `t-${i}` })),
    },
  };
}

describe("the dashboard's numbers", () => {
  it("puts each open task in one class, and counts no closed one", () => {
    const mix = taskMix(SNAPSHOT);
    const open = SNAPSHOT.table.subjects.filter((s) => s.closed === null).length;
    expect(openCount(mix)).toBe(open);
  });

  it("buckets closed and opened tasks into the last seven local days, today last", () => {
    const snapshot = withSubjects([
      { closed: "2027-01-15T09:00:00", created: "2027-01-14T09:00:00" },
      { closed: "2027-01-15T10:00:00", created: "2027-01-09T09:00:00" },
      { closed: "2027-01-08T10:00:00", created: "2027-01-01T09:00:00" },
    ]);
    const days = lastSevenDays(snapshot, NOW);
    expect(days).toHaveLength(7);
    expect(days.map((d) => d.closed)).toEqual([0, 0, 0, 0, 0, 0, 2]);
    expect(days.map((d) => d.opened)).toEqual([1, 0, 0, 0, 0, 1, 0]);
  });

  it.each([
    {
      change: "forward",
      now: "2027-03-15T00:30:00-04:00",
      starts: [
        "2027-03-09T00:00:00-05:00",
        "2027-03-10T00:00:00-05:00",
        "2027-03-11T00:00:00-05:00",
        "2027-03-12T00:00:00-05:00",
        "2027-03-13T00:00:00-05:00",
        "2027-03-14T00:00:00-05:00",
        "2027-03-15T00:00:00-04:00",
      ],
    },
    {
      change: "back",
      now: "2027-11-08T00:30:00-05:00",
      starts: [
        "2027-11-02T00:00:00-04:00",
        "2027-11-03T00:00:00-04:00",
        "2027-11-04T00:00:00-04:00",
        "2027-11-05T00:00:00-04:00",
        "2027-11-06T00:00:00-04:00",
        "2027-11-07T00:00:00-04:00",
        "2027-11-08T00:00:00-05:00",
      ],
    },
  ] as const)("uses half-open local days when clocks go $change", ({ now, starts }) => {
    vi.stubEnv("TZ", "America/New_York");
    const [first, , , , , transition, today] = starts;
    const offset = (at: string, ms: number) => new Date(Date.parse(at) + ms).toISOString();
    const snapshot = withSubjects([
      { closed: first, created: offset(first, -1) },
      { closed: offset(transition, -1), created: first },
      { closed: offset(today, -1), created: transition },
      { closed: now, created: today },
      { closed: null, created: offset(now, 1) },
    ]);

    const days = lastSevenDays(snapshot, Date.parse(now));
    expect(days.map((day) => day.start)).toEqual(starts.map((start) => Date.parse(start)));
    const weekday = new Intl.DateTimeFormat("en", { weekday: "long" });
    expect(days.map((day) => weekday.format(day.start))).toEqual([
      "Tuesday",
      "Wednesday",
      "Thursday",
      "Friday",
      "Saturday",
      "Sunday",
      "Monday",
    ]);
    expect(days.map((day) => day.closed)).toEqual([1, 0, 0, 0, 1, 1, 1]);
    expect(days.map((day) => day.opened)).toEqual([1, 0, 0, 0, 0, 1, 1]);
  });

  it("counts merge slots by where they stand and ignores cancelled and expired ones", () => {
    const slot = { ...(SNAPSHOT.status?.merge_slots[0] ?? {}) };
    const states = ["ordered", "preparing", "ready", "called", "merged", "cancelled", "expired"];
    const snapshot = {
      ...SNAPSHOT,
      status: {
        ...SNAPSHOT.status,
        merge_slots: states.map((state) => ({ ...slot, state })),
      },
    } as typeof SNAPSHOT;
    const mix = mergeMix(snapshot);
    expect(mix).toEqual({ merged: 1, merging: 1, preparing: 2, ready: 1 });
    expect(inQueue(mix)).toBe(4);
  });

  it("draws no default card for a workspace with nothing to say", () => {
    const quiet = {
      ...withSubjects([]),
      status: { ...SNAPSHOT.status, merge_slots: [] },
    } as typeof SNAPSHOT;
    expect(dashboardCards(quiet, NOW, { chantiers: undefined, lenses: [], plugins: [] })).toEqual(
      [],
    );
  });

  it("gives each card a `%` handle and its facts", () => {
    const refs = dashboardCards(SNAPSHOT, NOW, {
      chantiers: undefined,
      lenses: [],
      plugins: [],
    }).map((c) => c.item.ref);
    expect(refs[0]).toBe("tasks");
  });

  it("draws the Chantiers card first, and only once its files are set", () => {
    const step = { line: "- [ ] a", position: 0, state: "todo" as const, text: "a" };
    const view = {
      chantiers: [{ steps: [step], title: "SEO" }],
      configured: true,
      default_section: "To do",
      done: [{ steps: ["b · fait 15/01"], title: "SEO" }],
      titles: ["SEO"],
      week_start: "wednesday",
    };
    const cards = dashboardCards(SNAPSHOT, NOW, { chantiers: view, lenses: [], plugins: [] });
    expect(cards[0]?.item).toEqual({
      facts: ["SEO: 1 to do"],
      kind: "card",
      ref: "chantiers",
      title: "Chantiers",
    });
    const refs = (v: CardSources["chantiers"]) =>
      dashboardCards(SNAPSHOT, NOW, { chantiers: v, lenses: [], plugins: [] }).map(
        (c) => c.item.ref,
      );
    expect(refs({ ...view, configured: false })).not.toContain("chantiers");
    expect(refs({ ...view, chantiers: [] })).toContain("chantiers");
    expect(cards.find((c) => c.item.ref === "weekly")?.item.facts).toEqual([
      "done this week, SEO: b",
    ]);
    expect(refs({ ...view, error: "No such file" })).not.toContain("weekly");
  });

  it("draws an agent's lens as a card `lens:<id>`, after Overlord's own, saying what its script is up to", () => {
    const lens = {
      placement: "dashboard" as const,
      session: null,
      template: null,
      html: "<p>12</p>",
      id: "deploys",
      script: {
        error: null,
        every_s: 300,
        reasons: "it reads ~/.ssh",
        refreshed_ts: null,
        review: "rejected" as const,
      },
      set_by: "builder-3",
      set_ts: 1_800_000_000,
      created_ts: 1_800_000_000,
      title: "Deploys this week",
    };
    const cards = dashboardCards(SNAPSHOT, NOW, {
      chantiers: undefined,
      lenses: [lens],
      plugins: [],
    });
    const last = cards.at(-1);
    expect(last?.kind).toBe("lens");
    expect(last?.item).toEqual({
      facts: ["a lens set by builder-3", "Its refresh script was rejected: it reads ~/.ssh"],
      kind: "card",
      ref: "lens:deploys",
      title: "Deploys this week",
    });
    expect(cards[0]?.item.ref).toBe("tasks");
    const quiet = dashboardCards(SNAPSHOT, NOW, {
      chantiers: undefined,
      lenses: [{ ...lens, script: null }],
      plugins: [],
    });
    expect(quiet.at(-1)?.item.facts).toEqual(["a lens set by builder-3"]);
  });
});
