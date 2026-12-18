import type { TableTicket } from "@overlord/api/client/types.gen";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { snapshotOf } from "@overlord/api/testing/snapshot";
import { describe, expect, it } from "vitest";
import {
  chatProfile,
  currentTickets,
  profileBeside,
  profileWord,
  sessionAttention,
  sessionState,
  statusOf,
  statusWord,
  stopReason,
  type TicketFacts,
  ticketFacts,
  whyLines,
} from "./status";

const PANEL = snapshotOf(fixture);
const VOCAB = PANEL.vocab;

/** An open ticket as `crates/overlord/src/store/tickets.rs` serializes it, held by w1. */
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

describe("a ticket's status", () => {
  it("is done once closed, whatever its session does", () => {
    const closed = { ...OPEN, closed: "2027-01-15T09:00:00Z" };
    expect(statusOf(closed, facts({ busy: new Set(["w1"]), down: new Set(["w1"]) }))).toBe("done");
  });

  it("is open while no session holds it, or while it waits behind its session's current ticket", () => {
    expect(statusOf({ ...OPEN, session: null }, facts())).toBe("open");
    expect(statusOf(OPEN, facts({ current: new Map([["w1", "older"]]) }))).toBe("open");
  });

  it("is what its session's agent does on its current ticket: stopped, in a turn, between turns", () => {
    expect(statusOf(OPEN, facts({ down: new Set(["w1"]) }))).toBe("stopped");
    expect(statusOf(OPEN, facts({ busy: new Set(["w1"]) }))).toBe("working");
    expect(statusOf(OPEN, facts())).toBe("between");
  });

  it("is stalled while it has an open alert, unless its session's agent stopped", () => {
    const stall = {
      ...OPEN,
      alerts: [{ detail: "no turn for 45 min", kind: "stall", since: null }],
    };
    expect(statusOf(stall, facts({ busy: new Set(["w1"]) }))).toBe("stalled");
    expect(statusOf(stall, facts({ current: new Map([["w1", "older"]]) }))).toBe("stalled");
    expect(statusOf(stall, facts({ down: new Set(["w1"]) }))).toBe("stopped");
    expect(statusOf({ ...stall, alerts: [] }, facts())).toBe("between");
  });

  it("reads each session's current ticket as its oldest open one", () => {
    const later = { ...OPEN, created: "2027-01-15T09:00:00Z", slug: "later" };
    const done = { ...OPEN, closed: "2027-01-15T07:30:00Z", created: "2027-01-15T07:00:00Z" };
    expect([...currentTickets([later, { ...done, slug: "done" }, OPEN])]).toEqual([
      ["w1", "install-cats"],
    ]);
  });

  it("reads the fixture's tickets from the snapshot's sessions", () => {
    const read = ticketFacts(PANEL);
    expect((PANEL.table.subjects ?? []).map((s) => [s.slug, statusOf(s, read)])).toEqual([
      ["fix-login", "working"],
      ["docs-sweep", "open"],
      ["cache-bust", "between"],
      ["tidy-logs", "done"],
    ]);
  });
});

describe("a ticket its session holds between turns", () => {
  it("says the owner's word, the workspace's own when it has one", () => {
    expect(
      statusWord("between", { ...VOCAB, "state.live.between": { many: "r", one: "resting" } }),
    ).toBe("Resting");
  });

  it("names open and done in the workspace's words", () => {
    expect([statusWord("open", VOCAB), statusWord("done", VOCAB)]).toEqual(["Open", "Done"]);
  });
});

/** The fixture with Cy's pane gone: a session holding no ticket whose session stopped. */
const CY_DOWN = snapshotOf({
  ...fixture,
  status: {
    ...fixture.status,
    sessions: fixture.status.sessions.map((a) => (a.name === "Cy" ? { ...a, pane_gone: true } : a)),
  },
});

/** The fixture with Bob's current ticket stalled, and Cy's pane gone. */
const BOB_STALLED = snapshotOf({
  ...fixture,
  status: {
    ...fixture.status,
    sessions: fixture.status.sessions.map((a) => (a.name === "Cy" ? { ...a, pane_gone: true } : a)),
  },
  table: {
    ...fixture.table,
    subjects: fixture.table.subjects.map((s) =>
      s.id === "D"
        ? { ...s, alerts: [{ detail: "no turn for 45 min", kind: "stall", since: null }] }
        : s,
    ),
  },
});

describe("a session's state", () => {
  it("is working in a turn, between turns on its ticket, idle without one, the main session stopped while nothing holds its home", () => {
    const read = (name: string) => {
      const s = sessionState(PANEL, name);
      return [s.name, s.status, s.reason, s.task?.id ?? null];
    };
    expect(["Ann", "Bob", "Cy", "Lead"].map(read)).toEqual([
      ["Ann", "working", null, "B"],
      ["Bob", "between", null, "D"],
      ["Cy", "idle", null, null],
      ["Lead", "stopped", "Its session is not running", null],
    ]);
  });

  it("is stopped while its pane is gone, even with no ticket and a process the chat reads as running", () => {
    expect(sessionState(CY_DOWN, "Cy")).toMatchObject({
      reason: "Its session ended",
      status: "stopped",
    });
    expect(sessionState(CY_DOWN, "Cy", { busy: true, running: true }).status).toBe("stopped");
    // The chat reads the process as gone too, and says the one reason every other page gives.
    expect(sessionState(CY_DOWN, "Cy", { busy: false, running: false }).reason).toBe(
      "Its session ended",
    );
  });

  it("says why it stopped in the owner's words, never the operator's 'pane gone'", () => {
    expect(stopReason("ended")).toBe("its session ended");
    expect(stopReason("ended", 2)).toBe("their sessions ended");
    expect(stopReason("not-running", 2)).toBe("their sessions are not running");
  });

  it("takes the chat's fresher facts: a turn running, or the process gone", () => {
    expect(sessionState(PANEL, "Cy", { busy: true, running: true }).status).toBe("working");
    expect(sessionState(PANEL, "Ann", { busy: false, running: true }).status).toBe("between");
    expect(sessionState(PANEL, "Cy", { busy: false, running: false })).toMatchObject({
      reason: "Its session is not running",
      status: "stopped",
    });
  });

  it("lists the sessions that need the owner, stopped before stalled, the main session left to its banner", () => {
    expect(sessionAttention(CY_DOWN).map((a) => [a.name, a.status])).toEqual([["Cy", "stopped"]]);
    expect(sessionAttention(PANEL)).toEqual([]);
    expect(sessionAttention(BOB_STALLED).map((a) => [a.name, a.status, a.reason])).toEqual([
      ["Cy", "stopped", "Its session ended"],
      ["Bob", "stalled", "No turn for 45 min"],
    ]);
  });

  it("names a profile beside the session only when it says more than the name", () => {
    expect([
      profileBeside("Lead", "Lead"),
      profileBeside("w1", "Agent"),
      profileBeside("Ann", ""),
    ]).toEqual([null, "Agent", null]);
  });
});

describe("a chat header's profile", () => {
  it("names a special profile in the workspace's words and none for a plain session", () => {
    expect([
      chatProfile("w1", { main: false, profile: "worker" }, VOCAB),
      chatProfile("Lead", { main: true, profile: "lead" }, VOCAB),
      chatProfile("Ada", { main: true, profile: "lead" }, VOCAB),
      chatProfile(
        "s1",
        { main: false, profile: "orchestrator" },
        { ...VOCAB, orchestrator: { many: "lookouts", one: "lookout" } },
      ),
    ]).toEqual([null, null, "Lead", "Lookout"]);
  });
});

describe("what a session's state tap explains", () => {
  it("names every profile, a worker's too, and the main session by the workspace's word for it", () => {
    expect(profileWord({ main: false, profile: "worker" }, VOCAB)).toBe("Worker");
    expect(profileWord({ main: true, profile: "lead" }, VOCAB)).toBe("Lead");
    expect(profileWord({ main: false, profile: null }, VOCAB)).toBeNull();
  });

  it("gives the reason of a stop or stall first, else what a task between turns waits on, else nothing", () => {
    // What overlordd says the task waits on, word for word: the fixture's, wherever the server's wording goes.
    const annWaits = fixture.table.subjects.find((s) => s.id === "B")?.waiting;
    expect(whyLines(sessionState(CY_DOWN, "Cy"))).toEqual(["Its session ended"]);
    expect(whyLines(sessionState(PANEL, "Ann", { busy: false, running: true }))).toEqual([
      annWaits?.text,
      annWaits?.detail,
    ]);
    expect(whyLines(sessionState(PANEL, "Ann", { busy: true, running: true }))).toEqual([]);
    expect(whyLines(sessionState(PANEL, "Cy"))).toEqual([]);
  });
});
