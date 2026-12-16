import type { AskJson, EndedPin, PinView } from "@overlord/api/client/types.gen";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { snapshotOf } from "@overlord/api/testing/snapshot";
import { describe, expect, it } from "vitest";
import {
  endedLabel,
  mainAsks,
  mainPins,
  openNotesCount,
  readNotes,
  undoable,
  untilLabel,
} from "./lists";

const PANEL = snapshotOf(fixture);
const PINS = PANEL.status?.pins ?? [];
/** The fixture's `what`, which the tests build on: a fixture that lost it fails loudly. */
function kept<T>(found: T | undefined, what: string): T {
  if (found === undefined) {
    throw new Error(`the fixture lost its ${what}`);
  }
  return found;
}

const NOTE = kept(
  PINS.find((p) => p.id === "H"),
  "lead pin",
);

function pin(id: string, level: string, created: string, kind: PinView["kind"] = "note"): PinView {
  return {
    ...NOTE,
    created,
    id,
    kind,
    level,
    path: kind === "doc" ? `/tmp/${id}.md` : null,
    source: null,
  };
}

const ANN_ASK = kept(PANEL.asks[0], "ask");

function ask(id: number, session: string, created: string | null): AskJson {
  return { ...ANN_ASK, created, id, session: session };
}

const VOCAB = { ticket: { many: "jobs", one: "job" }, todo: { many: "chores", one: "chore" } };

describe("mainPins", () => {
  it("leaves out a pin that waits on a todo while the todos are off", () => {
    const waiting = {
      ...pin("wait", "NONE", "2027-01-15T08:00:00Z"),
      until: { kind: "todo" as const, ref: "T1" },
    };
    const pins = [waiting, pin("plain", "NONE", "2027-01-15T07:00:00Z")];
    expect(mainPins(pins, true).map((p) => p.id)).toEqual(["wait", "plain"]);
    expect(mainPins(pins, false).map((p) => p.id)).toEqual(["plain"]);
  });

  it("keeps every open pin: the main session's notes and documents, a job's pin and an artifact's", () => {
    expect(mainPins(PINS, true).map((p) => p.id)).toEqual(["H", "K", "J"]);
  });

  it("puts the most urgent level first, then the newest, a note and a document alike", () => {
    const pins = [
      pin("old", "NONE", "2027-01-15T08:00:00Z"),
      pin("doc", "NONE", "2027-01-15T09:30:00Z", "doc"),
      pin("new", "NONE", "2027-01-15T09:00:00Z"),
      pin("high", "HIGH", "2027-01-15T07:00:00Z"),
      pin("odd", "WHATEVER", "2027-01-15T10:00:00Z"),
      { ...pin("art", "NONE", "2027-01-15T09:45:00Z"), source: "artifact:art-k3j9x2qd" },
      { ...pin("job", "CRITICAL", "2027-01-15T11:00:00Z"), source: "upgrade" },
    ];
    expect(mainPins(pins, true).map((p) => p.id)).toEqual([
      "job",
      "high",
      "art",
      "doc",
      "new",
      "old",
      "odd",
    ]);
  });
});

describe("readNotes and openNotesCount", () => {
  it("lists the open pins in order and what ended, and counts the open ones for the rail", () => {
    const notes = readNotes(PANEL);
    expect(notes.on).toBe(true);
    expect(notes.open?.map((p) => p.id)).toEqual(["H", "K", "J"]);
    expect(notes.done).toBe(PANEL.status?.pins_done);
    expect(openNotesCount(PANEL)).toBe(3);
  });

  it("counts nothing while the workspace hides its pins or its status is not read", () => {
    const off = { ...PANEL, sections: { ...PANEL.sections, pins: false } };
    expect(readNotes(off).on).toBe(false);
    expect(openNotesCount(off)).toBeNull();
    const unread = { ...PANEL, status: undefined };
    expect(readNotes(unread)).toMatchObject({ done: [], open: null });
    expect(openNotesCount(unread)).toBeNull();
  });
});

describe("leadAsks", () => {
  it("keeps the main session's asks, the oldest first and one of unknown age last", () => {
    const asks = [
      ask(1, "Ann", "2027-01-15T08:00:00Z"),
      ask(2, "Lead", null),
      ask(3, "Lead", "2027-01-15T09:00:00Z"),
      ask(4, "Lead", "2027-01-15T08:30:00Z"),
    ];
    expect(mainAsks(asks, "Lead").map((a) => a.id)).toEqual([4, 3, 2]);
  });
});

describe("untilLabel", () => {
  it("names what ends a pin in the workspace's words", () => {
    expect(untilLabel({ kind: "pr", ref: "acme/app#687" }, VOCAB)).toBe("#687 lands");
    expect(untilLabel({ kind: "ticket", ref: "fix-login" }, VOCAB)).toBe("job fix-login closes");
    expect(untilLabel({ kind: "todo", ref: "T12" }, VOCAB)).toBe("chore T12 closes");
  });
});

describe("endedLabel and undoable", () => {
  const NOW = Date.parse("2027-01-15T08:00:00Z");
  const ended = (
    why: EndedPin["ended"],
    until: PinView["until"] = null,
    expires: string | null = null,
  ): EndedPin => ({
    ...NOTE,
    done: "2027-01-15T07:00:00Z",
    ended: why,
    expires,
    until,
  });

  it("says why a pin ended in the workspace's words", () => {
    expect(endedLabel(ended("ticket", { kind: "ticket", ref: "fix-login" }), VOCAB)).toBe(
      "Job fix-login closed",
    );
    expect(endedLabel(ended("pr", { kind: "pr", ref: "acme/app#687" }), VOCAB)).toBe(
      "#687 merged or closed",
    );
    expect(endedLabel(ended("expired"), VOCAB)).toBe("Expired");
    expect(endedLabel(ended("done"), VOCAB)).toBe("Marked done");
    expect(endedLabel(ended("todo", { kind: "todo", ref: "T12" }), VOCAB)).toBe("Chore T12 closed");
    expect(endedLabel(ended("replaced"), VOCAB)).toBe("Pinned again");
  });

  it("offers Undo only where reopening holds: never after its condition or its expiry ended it", () => {
    expect(undoable(ended("done"), NOW)).toBe(true);
    expect(undoable(ended("artifact", null, "2027-01-16T08:00:00Z"), NOW)).toBe(true);
    expect(undoable(ended("done", null, "2027-01-15T07:59:00Z"), NOW)).toBe(false);
    expect(undoable(ended("ticket", { kind: "ticket", ref: "fix-login" }), NOW)).toBe(false);
    expect(undoable(ended("pr", { kind: "pr", ref: "acme/app#687" }), NOW)).toBe(false);
    expect(undoable(ended("expired"), NOW)).toBe(false);
    expect(undoable(ended("todo", { kind: "todo", ref: "T12" }), NOW)).toBe(false);
    expect(undoable(ended("replaced"), NOW)).toBe(false);
  });
});
