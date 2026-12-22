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
  it("draws exactly the open tasks: no closed predecessor, no blocker, no dangling reference", () => {
    const base = graphSnapshot(30, { projects: true });
    const openSlugs = base.table.subjects.filter((s) => s.closed === null).map((s) => s.slug);
    const closed = base.table.subjects.filter((s) => s.closed !== null).map((s) => s.slug);
    expect(closed).toContain("tasks-graph-design");
    const [first] = base.blockers;
    const dangling = {
      ...base,
      blockers: [
        ...base.blockers,
        {
          ...first,
          clears: { kind: "task", ref: "tasks-graph-design" },
          kind: "wait-task",
          slug: openSlugs[0],
        },
        {
          ...first,
          clears: { kind: "task", ref: "no-such-ticket" },
          kind: "wait-task",
          slug: openSlugs[1],
        },
      ] as BlockerJson[],
      table: {
        ...base.table,
        subjects: base.table.subjects.map((s) =>
          s.slug === openSlugs[2] ? { ...s, follows: "no-such-ticket" } : s,
        ),
      },
    };
    const g = taskGraphOf(dangling, panelRows(dangling));
    expect(g.nodes.map((n) => n.id).toSorted()).toEqual(openSlugs.toSorted());
    for (const e of g.edges) {
      expect(openSlugs).toContain(e.from);
      expect(openSlugs).toContain(e.to);
    }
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
    expect(g.nodes.every((n) => n.kind === "task")).toBe(true);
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

  it("draws a continues edge only while the followed task is open, and never a node for a closed one", () => {
    expect(edgesOfKind(graphOf(30), "continues")).toEqual([]);
    const g = graphOf(30, true);
    expect(g.byId.has("tasks-graph-design")).toBe(false);
    expect(edgesOfKind(g, "continues").some((e) => e.from === "tasks-graph-design")).toBe(false);
    const base = graphSnapshot(30, { projects: true });
    const [a, b] = base.table.subjects.filter((s) => s.closed === null);
    const linked = {
      ...base,
      table: {
        ...base.table,
        subjects: base.table.subjects.map((s) =>
          s.slug === b?.slug ? { ...s, follows: a?.slug ?? null } : s,
        ),
      },
    };
    expect(edgesOfKind(taskGraphOf(linked, panelRows(linked)), "continues")).toContainEqual(
      expect.objectContaining({ from: a?.slug, to: b?.slug }),
    );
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
    expect(clusters.find((c) => c.key === "les-sherpas/overlord")?.members).toContain(
      "slot-claims-api",
    );
    expect(clusterOf.get("parole-transcription")).toBe("/home/loup/code/parole");
  });

  it("keeps same-named repositories and local checkouts in separate clusters", () => {
    const base = graphSnapshot(10);
    const snapshot = {
      ...base,
      table: {
        ...base.table,
        subjects: base.table.subjects.map((s) => {
          switch (s.slug) {
            case "slot-claims-api":
              return { ...s, links: s.links.map((link) => ({ ...link, repo: "one/service" })) };
            case "ticket-follows-column":
              return { ...s, links: s.links.map((link) => ({ ...link, repo: "two/service" })) };
            case "blocker-history":
              return { ...s, links: [], repo: "/local/service/" };
            default:
              return s;
          }
        }),
      },
    };
    const { clusters } = clustersOf(taskGraphOf(snapshot, panelRows(snapshot)), "repo");
    expect(clusters).toEqual(
      expect.arrayContaining([
        expect.objectContaining({
          key: "one/service",
          label: "one/service",
          members: ["slot-claims-api"],
        }),
        expect.objectContaining({
          key: "two/service",
          label: "two/service",
          members: ["ticket-follows-column"],
        }),
        expect.objectContaining({
          key: "/local/service",
          label: "/local/service",
          members: ["blocker-history"],
        }),
        expect.objectContaining({ key: "les-sherpas/overlord", label: "overlord" }),
      ]),
    );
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
