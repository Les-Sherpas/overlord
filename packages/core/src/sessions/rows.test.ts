import type { TableTicket } from "@overlord/api/client/types.gen";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { snapshotOf } from "@overlord/api/testing/snapshot";
import { describe, expect, it } from "vitest";
import { attentionOf } from "./attention";
import { heldMark, heldOn, panelRows } from "./rows";

const PANEL = snapshotOf(fixture);

describe("panelRows", () => {
  it("puts what needs the eye first: the stuck ticket, then the one asking the owner, then the quiet ones, then the closed", () => {
    const rows = panelRows(PANEL);
    expect(rows.map((r) => [r.subject.slug, attentionOf(r)])).toEqual([
      ["cache-bust", "warn"],
      ["fix-login", "info"],
      ["docs-sweep", undefined],
      ["tidy-logs", undefined],
    ]);
    expect(rows.map((r) => r.order)).toEqual([0, 1, 2, 3]);
  });

  it("gives a session's pending ask to the ticket it runs now, not to one queued behind it", () => {
    const queued = {
      ...fixture.table.subjects[0],
      created: "2027-01-15T09:00:00Z",
      slug: "fix-logout",
      title: "Fix the logout",
    };
    const rows = panelRows(
      snapshotOf({
        ...fixture,
        table: { ...fixture.table, subjects: [...fixture.table.subjects, queued] },
      }),
    );
    const asksOf = (slug: string) => rows.find((r) => r.subject.slug === slug)?.asks;
    expect(asksOf("fix-login")?.map((a) => a.id)).toEqual([1]);
    expect(asksOf("fix-logout")).toEqual([]);
    expect(asksOf("cache-bust")).toEqual([]);
  });
});

describe("heldMark", () => {
  const NOW = Date.parse("2027-01-15T10:00:00Z");
  const state = {
    confidence: { reason: "The turns read cleanly.", value: 0.8 },
    progress: 0.6,
    remaining: "the merge",
    remaining_minutes: 10,
    summary: "Rebased; waits for CI.",
    updated_at: "2027-01-15T08:00:00Z",
  };
  // A run with nothing new moves `last_ok`; the held state's age is when turns were last read.
  const watcher = { error: null, held: true, last_ok: "2027-01-15T09:59:50Z", stale: false, state };
  const ticket = (waiting: Record<string, unknown>) =>
    ({ ...fixture.table.subjects[0], waiting, watcher }) as unknown as TableTicket;

  it("names the card a quiet ticket waits on, aged from its last read turns", () => {
    const held = ticket({
      card: { clears: { kind: "checks", ref: "o/r#3" }, id: "B12", owner: null, prose: "" },
      detail: "",
      kind: "blocker",
      text: "wait-pr-checks-done",
    });
    expect(heldOn(held)).toBe("waits on a PR");
    expect(heldMark(held, NOW)).toBe("as of 2h ago, waits on a PR");
  });

  it("says who a guard card waits on as the status sentence does: the user", () => {
    const guard = ticket({
      card: {
        clears: { kind: "moved-on", ref: "w1" },
        id: "B13",
        kind: "rule",
        owner: null,
        prose: "",
      },
      detail: "",
      kind: "blocker",
      text: "rule",
    });
    expect(heldOn(guard)).toBe("waits for you");
  });

  it("names the task a quiet ticket waits on", () => {
    expect(heldOn(ticket({ detail: "", kind: "dep", text: "Waits on v", ticket: "v" }))).toBe(
      "waits on a task",
    );
  });

  it("keeps the age and what stopped it for a ticket queued behind another", () => {
    const queued = ticket({ detail: "", kind: "queued", text: "Queued behind F", ticket: "f" });
    expect(heldOn(queued)).toBeNull();
    expect(heldMark(queued, NOW)).toBe("as of 2h ago, before it was queued");
  });
});
