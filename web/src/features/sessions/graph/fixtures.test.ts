import type { Snapshot } from "@overlord/api/client/types.gen";
import { subjectRow } from "@overlord/core/sessions/rows";
import { ticketFacts } from "@overlord/core/sessions/status";
import { type TaskStatusKey, taskStatusKeyOf } from "@overlord/core/sessions/taskStatus";
import { describe, expect, it } from "vitest";
import { type GraphFixtureSize, graphSnapshot } from "./fixtures";

const open = (s: Snapshot) => s.table.subjects.filter((t) => t.closed === null);

function keysOf(s: Snapshot): Map<string, TaskStatusKey> {
  const facts = ticketFacts(s);
  return new Map(
    open(s).map((t) => [t.slug, taskStatusKeyOf(subjectRow(t, facts, s.asks))] as const),
  );
}

describe("graphSnapshot", () => {
  it.each([10, 30, 60] as GraphFixtureSize[])("has exactly %i open tasks", (size) => {
    const s = graphSnapshot(size);
    expect(open(s)).toHaveLength(size);
    expect(new Set(open(s).map((t) => t.slug)).size).toBe(size);
  });

  it("reaches every status of the mock at 30 tasks", () => {
    const keys = new Set(keysOf(graphSnapshot(30)).values());
    for (const k of [
      "stuck",
      "you",
      "checks-red",
      "working",
      "checks",
      "merge",
      "task",
      "condition",
      "not-started",
    ] as const) {
      expect(keys).toContain(k);
    }
  });

  it("chains the migrations.rs slots (the mock's chain of five) in one repo with increasing positions", () => {
    const slots = (graphSnapshot(30).status?.merge_slots ?? []).filter((m) =>
      m.areas.includes("crates/overlord-db/src/migrations.rs"),
    );
    expect(slots).toHaveLength(5);
    expect(new Set(slots.map((m) => m.repo)).size).toBe(1);
    const sorted = slots.toSorted((a, b) => (a.position ?? 0) - (b.position ?? 0));
    expect(sorted.map((m) => m.position)).toEqual([1, 2, 3, 4, 5]);
    expect(sorted[1]?.depends).toEqual([sorted[0]?.slot]);
    expect(sorted[1]?.waiting).toMatch(/^after slot #\d+: both change /u);
  });

  it("carries wait-task blockers and one gate of each kind", () => {
    const kinds = graphSnapshot(30).blockers.map((b) => b.clears.kind);
    expect(graphSnapshot(30).blockers.some((b) => b.kind === "wait-task")).toBe(true);
    for (const k of ["hand", "checks", "run", "time"]) {
      expect(kinds).toContain(k);
    }
  });

  it("puts tickets in projects and chains only with projects: true", () => {
    const withProjects = graphSnapshot(30, { projects: true });
    expect(withProjects.table.subjects.some((t) => t.project !== null)).toBe(true);
    expect(withProjects.table.subjects.some((t) => t.follows !== null)).toBe(true);
    expect(withProjects.table.subjects.some((t) => t.closed !== null)).toBe(true);
    const plain = graphSnapshot(30);
    expect(plain.table.subjects.every((t) => t.project === null && t.follows === null)).toBe(true);
    expect(plain.projects).toEqual([]);
  });
});
