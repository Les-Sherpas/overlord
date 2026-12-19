import type { BlockerJson } from "@overlord/api/client/types.gen";
import { pulseOf } from "@overlord/core/sessions/attention";
import { panelRows } from "@overlord/core/sessions/rows";
import {
  chainOf,
  clustersOf,
  graphSignature,
  neighboursOf,
  repoName,
  type TaskGraph,
  taskGraphOf,
} from "@overlord/core/sessions/taskGraph";
import { describe, expect, it } from "vitest";
import { type GraphFixtureSize, graphSnapshot } from "./fixtures";

function graphOf(size: GraphFixtureSize, projects = false): TaskGraph {
  const snapshot = graphSnapshot(size, { projects });
  return taskGraphOf(snapshot, panelRows(snapshot));
}

const edgesOfKind = (g: TaskGraph, kind: string) => g.edges.filter((e) => e.kind === kind);

describe("taskGraphOf", () => {
  it("makes a node of every open task and of nothing closed", () => {
    expect(graphOf(30).nodes.filter((n) => n.kind === "task")).toHaveLength(30);
  });

  it("draws a depends edge from what a task waits on to the waiter", () => {
    const g = graphOf(30);
    expect(g.edges).toContainEqual(
      expect.objectContaining({
        from: "parole-web-default-origin",
        kind: "depends",
        to: "parole-go-live",
      }),
    );
  });

  it("chains the merge queue in order, each slot after the one ahead that shares its file", () => {
    const g = graphOf(30);
    const merges = edgesOfKind(g, "merges").map((e) => `${e.from}>${e.to}`);
    expect(merges).toContain("slot-claims-api>ticket-follows-column");
    expect(merges).toContain("ticket-follows-column>blocker-history");
    expect(merges).toContain("blocker-history>task-deps-resolved");
    expect(merges).toContain("task-deps-resolved>merge-train-ttl");
    expect(edgesOfKind(g, "merges").find((e) => e.to === "ticket-follows-column")?.why).toBe(
      "both change migrations.rs",
    );
  });

  it("draws no node or edge for a card that waits on something that is not a task", () => {
    const snapshot = graphSnapshot(30);
    const waits = snapshot.blockers.filter((b) => b.clears.kind !== "task");
    // The board carries gates of every kind (you, checks, a run, a time) besides the task links.
    expect(new Set(waits.map((b) => b.clears.kind))).toEqual(
      new Set(["hand", "checks", "run", "time"]),
    );
    const g = taskGraphOf(snapshot, panelRows(snapshot));
    expect(g.nodes.every((n) => n.kind === "task" || n.kind === "ghost")).toBe(true);
    expect(g.nodes.filter((n) => n.kind === "task")).toHaveLength(30);
    expect(g.edges.every((e) => ["depends", "merges", "continues"].includes(e.kind))).toBe(true);
    const ends = new Set(g.edges.flatMap((e) => [e.from, e.to]));
    expect([...ends].every((id) => g.byId.has(id))).toBe(true);
    // Probe and local-jobs waits, the ones that drew squares, behave the same.
    const probe = {
      ...waits[0],
      clears: { kind: "probe", ref: "ci-green-on-head" },
      kind: "wait",
      name: "probe:ci-green-on-head",
    } as BlockerJson;
    const local = { ...probe, clears: { kind: "local-jobs", ref: "SleepyVolta-4b9d" } };
    const more = { ...snapshot, blockers: [...snapshot.blockers, probe, local] };
    expect(taskGraphOf(more, panelRows(more)).nodes).toEqual(g.nodes);
    expect(taskGraphOf(more, panelRows(more)).edges).toEqual(g.edges);
  });

  it("draws no continues edge until the API serves follows, and a ghost for a closed predecessor once it does", () => {
    expect(edgesOfKind(graphOf(30), "continues")).toEqual([]);
    const g = graphOf(30, true);
    expect(edgesOfKind(g, "continues")).toContainEqual(
      expect.objectContaining({ from: "tasks-graph-design", to: "tasks-graph-design-2" }),
    );
    expect(g.byId.get("tasks-graph-design")?.kind).toBe("ghost");
  });

  it("sizes a dot by how many tasks wait downstream of it", () => {
    const g = graphOf(30);
    const holds = (id: string) => {
      const n = g.byId.get(id);
      return n?.kind === "task" ? n.holds : -1;
    };
    expect(holds("slot-claims-api")).toBe(4);
    expect(holds("merge-train-ttl")).toBe(0);
  });
});

describe("clustersOf", () => {
  it("groups by repository, the repository of a task's pull request first", () => {
    const g = graphOf(30);
    const { clusters, clusterOf } = clustersOf(g, "repo");
    expect(clusters.find((c) => c.key === "overlord")?.members).toContain("slot-claims-api");
    expect(clusterOf.get("parole-transcription")).toBe("parole");
  });

  it("groups by shared file: the migrations.rs chain together, a task sharing nothing ungrouped", () => {
    const g = graphOf(30);
    const { clusters, clusterOf } = clustersOf(g, "files");
    const chain = clusters.find((c) => c.label === "migrations.rs");
    expect(chain?.members).toEqual(
      expect.arrayContaining(["slot-claims-api", "ticket-follows-column", "merge-train-ttl"]),
    );
    expect(clusterOf.has("parole-transcription")).toBe(false);
  });

  it("offers no project grouping until tickets carry one, and groups by it after", () => {
    expect(graphOf(30).hasProjects).toBe(false);
    expect(clustersOf(graphOf(30), "project").clusters).toEqual([]);
    const g = graphOf(30, true);
    expect(g.hasProjects).toBe(true);
    const { clusterOf, clusters } = clustersOf(g, "project");
    expect(clusterOf.get("ecluse-batch-mode")).toBe("ecluse");
    expect(clusters.find((c) => c.key === "ecluse")?.label).toBe("écluse standalone");
  });

  it("puts a closed predecessor in the hull of the task that continues it", () => {
    const g = graphOf(30, true);
    expect(clustersOf(g, "project").clusterOf.get("tasks-graph-design")).toBe("graph");
  });

  it("lists the cluster with the loudest member first", () => {
    const { clusters } = clustersOf(graphOf(30), "repo");
    expect(clusters[0]?.worst).toBeDefined();
    expect(clusters[0]?.loud).toBeGreaterThan(0);
  });
});

describe("what a hover and a pin light", () => {
  it("lights a hovered task and its direct neighbours only", () => {
    const g = graphOf(30);
    const lit = neighboursOf(g, "ticket-follows-column");
    expect([...lit].toSorted()).toEqual(
      ["blocker-history", "slot-claims-api", "ticket-follows-column"].toSorted(),
    );
  });

  it("lights a pinned task's whole chain, up and down", () => {
    const g = graphOf(30);
    const chain = chainOf(g, "blocker-history");
    for (const id of [
      "slot-claims-api",
      "ticket-follows-column",
      "blocker-history",
      "task-deps-resolved",
      "merge-train-ttl",
    ]) {
      expect(chain.has(id)).toBe(true);
    }
    expect(chain.has("parole-transcription")).toBe(false);
  });
});

describe("pulse classes", () => {
  it("lights, for each pulse count, exactly the tasks that count counts", () => {
    const snapshot = graphSnapshot(30);
    const rows = panelRows(snapshot);
    const g = taskGraphOf(snapshot, rows);
    const pulse = pulseOf(rows);
    for (const c of ["down", "stuck", "asking", "working"] as const) {
      const lit = g.nodes.filter((n) => n.kind === "task" && n.pulse.includes(c));
      expect(lit).toHaveLength(pulse[c]);
    }
  });
});

describe("graphSignature", () => {
  it("is the same for a refresh that moved only a status or a progress", () => {
    const a = graphSnapshot(30);
    const b = graphSnapshot(30);
    const rowsA = panelRows(a);
    const ga = taskGraphOf(a, rowsA);
    const gb = taskGraphOf(b, panelRows(b));
    expect(graphSignature(gb, clustersOf(gb, "repo"))).toBe(
      graphSignature(ga, clustersOf(ga, "repo")),
    );
  });

  it("changes when a task joins, a link appears or the grouping changes", () => {
    const small = graphOf(10);
    const big = graphOf(30);
    expect(graphSignature(big, clustersOf(big, "repo"))).not.toBe(
      graphSignature(small, clustersOf(small, "repo")),
    );
    expect(graphSignature(big, clustersOf(big, "repo"))).not.toBe(
      graphSignature(big, clustersOf(big, "files")),
    );
  });
});

describe("repoName", () => {
  it("shortens an owner/name and a local path to the repository's name", () => {
    expect(repoName("les-sherpas/overlord")).toBe("overlord");
    expect(repoName("/home/loup/code/overlord/")).toBe("overlord");
  });
});
