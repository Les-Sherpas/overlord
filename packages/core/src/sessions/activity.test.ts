import type { TableTicket } from "@overlord/api/client/types.gen";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { snapshotOf } from "@overlord/api/testing/snapshot";
import { describe, expect, it } from "vitest";
import { activityOf, activityWord } from "./activity";
import type { TicketFacts } from "./status";

const VOCAB = snapshotOf(fixture).vocab;

const OPEN: TableTicket = {
  session: "w1",
  closed: null,
  created: "2027-01-15T08:00:00Z",
  id: "BG",
  level: "NONE",
  slug: "install-cats",
  title: "Install the cats",
};

const facts = (over: Partial<TicketFacts> = {}): TicketFacts => ({
  busy: new Set(),
  current: new Map([["w1", "install-cats"]]),
  down: new Set(),
  host: new Map([["w1", "idle"]]),
  incident: new Map(),
  nodes: new Map(),
  ...over,
});

describe("a ticket's activity", () => {
  it("is the session host's word for its session: working, idle, asking while it holds a form", () => {
    expect(activityOf(OPEN, facts({ host: new Map([["w1", "working"]]) }))).toBe("working");
    expect(activityOf(OPEN, facts({ host: new Map([["w1", "idle"]]) }))).toBe("idle");
    expect(activityOf(OPEN, facts({ host: new Map([["w1", "blocked"]]) }))).toBe("asking");
  });

  it("is starting before the host's first answer, and idle for a word it does not know", () => {
    expect(activityOf(OPEN, facts({ host: new Map([["w1", null]]) }))).toBe("starting");
    expect(activityOf(OPEN, facts({ host: new Map([["w1", "retrying"]]) }))).toBe("idle");
  });

  it("is stopped when the host knows no home for its session, whatever else is said of it", () => {
    const working = new Map([["w1", "working"]]);
    expect(activityOf(OPEN, facts({ down: new Set(["w1"]), host: working }))).toBe("stopped");
    expect(activityOf(OPEN, facts({ host: new Map() }))).toBe("stopped");
    expect(
      activityOf(OPEN, facts({ down: new Set(["w1"]), incident: new Map([["w1", "429"]]) })),
    ).toBe("stopped");
  });

  it("is incident while the supervisor holds an open provider incident on a live session", () => {
    expect(
      activityOf(
        OPEN,
        facts({ host: new Map([["w1", "working"]]), incident: new Map([["w1", "429"]]) }),
      ),
    ).toBe("incident");
  });

  it("is none while no session works it: unassigned, or queued behind its session's current ticket", () => {
    expect(activityOf({ ...OPEN, session: null }, facts())).toBe("none");
    expect(activityOf(OPEN, facts({ current: new Map([["w1", "older"]]) }))).toBe("none");
  });

  it("is nothing once closed, whatever its session does", () => {
    const closed = { ...OPEN, closed: "2027-01-15T09:00:00Z" };
    expect(activityOf(closed, facts({ host: new Map([["w1", "working"]]) }))).toBeNull();
  });
});

describe("an activity in words", () => {
  it("says every activity in words", () => {
    expect(activityWord("none", VOCAB)).toBe("No session");
    expect(activityWord("starting", VOCAB)).toBe("Starting");
  });
});
