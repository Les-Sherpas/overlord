import type { AskJson, TableTicket } from "@overlord/api/client/types.gen";
import { describe, expect, it } from "vitest";
import type { Activity } from "./activity";
import { attentionOf, attentionRank, pulseOf } from "./attention";
import type { SubjectRow } from "./rows";

const SUBJECT: TableTicket = {
  closed: null,
  created: "2027-01-15T08:00:00Z",
  id: "B",
  level: "NONE",
  session: "w1",
  slug: "fix-login",
  title: "Fix the login redirect",
};

const ASK: AskJson = {
  call: null,
  created: null,
  html: "<form></form>",
  id: 1,
  session: "w1",
  slug: null,
  urgent: null,
};

function row(
  activity: Activity | null,
  subject: Partial<TableTicket> = {},
  asks: readonly AskJson[] = [],
): SubjectRow {
  return {
    activity,
    asks,
    held: false,
    incident: null,
    node: null,
    state: null,
    status: "working",
    subject: { ...SUBJECT, ...subject },
  };
}

describe("attentionOf", () => {
  it("calls a stopped session destructive, whatever else the ticket says", () => {
    expect(attentionOf(row("stopped"))).toBe("destructive");
  });

  it("calls an incident, a stalled run and a watcher behind warn", () => {
    expect(attentionOf(row("incident"))).toBe("warn");
    const alerts = [{ detail: "idle and silent for 12m", kind: "stagnant", since: null }];
    expect(attentionOf(row("working", { alerts }))).toBe("warn");
    const watcher = { held: false, stale: true } as TableTicket["watcher"];
    expect(attentionOf(row("working", { watcher }))).toBe("warn");
  });

  it("calls a session holding a form for the owner info", () => {
    expect(attentionOf(row("asking"))).toBe("info");
  });

  it("calls a working session with an ask pending info: it waits on the owner though its host says working", () => {
    expect(attentionOf(row("working", {}, [ASK]))).toBe("info");
  });

  it("keeps a down or stuck ticket louder than its pending ask", () => {
    expect(attentionOf(row("stopped", {}, [ASK]))).toBe("destructive");
    expect(attentionOf(row("incident", {}, [ASK]))).toBe("warn");
  });

  it("is silent while the ticket moves and for a closed one", () => {
    expect(attentionOf(row("working"))).toBeUndefined();
    expect(attentionOf(row("idle"))).toBeUndefined();
    expect(attentionOf(row(null))).toBeUndefined();
  });
});

describe("attentionRank", () => {
  it("ranks down, then stuck, then waiting on the owner, then every quiet row", () => {
    const ranks = [row("idle"), row("asking"), row("incident"), row("stopped"), row("working")].map(
      attentionRank,
    );
    expect(ranks).toEqual([3, 2, 1, 0, 3]);
  });
});

describe("pulseOf", () => {
  it("counts each open ticket once, in the loudest class it falls in, and skips closed ones", () => {
    const alerts = [{ detail: "idle", kind: "stagnant", since: null }];
    expect(
      pulseOf([
        row("working"),
        row("working", { alerts }),
        row("stopped"),
        row("asking"),
        row("none"),
        row(null),
      ]),
    ).toEqual({ asking: 1, down: 1, open: 5, stuck: 1, working: 1 });
  });

  it("counts a working ticket whose session has an ask pending as working and as asking the owner", () => {
    expect(pulseOf([row("working", {}, [ASK]), row("working")])).toEqual({
      asking: 1,
      down: 0,
      open: 2,
      stuck: 0,
      working: 2,
    });
  });
});
