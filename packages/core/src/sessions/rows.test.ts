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
