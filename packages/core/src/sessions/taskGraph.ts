/**
 * The Tasks page's Graph view as data: every open ticket a node, every relation the API serves an edge, and the
 * clusters the view pulls nodes toward. Pure: the simulation and the drawing live in the web app.
 *
 * Edge direction: `from` is upstream (what is waited on, merges first, was continued) and `to` the task downstream of it,
 * so "to waits on from". Four kinds:
 * - `depends`: a `wait-task` card (any card whose `clears` is a `task`): `slug` waits on `clears.ref`;
 * - `merges`: merge order on one repository's base: `SlotRow.after` once served, `SlotRow.depends`, overlordd's
 *   `waiting` prose "after slot #N: …", and consecutive queue positions whose areas overlap;
 * - `continues`: `Ticket.follows` once served; the followed ticket, closed, is a ghost node;
 * - `blocked`: a card that waits on something that is not a task (you, the review pool, a run, a time) points at a hub.
 */

import type { BlockerJson, ClearsJson, SlotRow, Snapshot } from "@overlord/api/client/types.gen";
import { type Attention, attentionOf, type PulseClass, pulseClassesOf } from "./attention";
import type { SubjectRow } from "./rows";
import { type TaskStatusKey, taskStatusKeyOf } from "./taskStatus";

export type TaskGraphEdgeKind = "depends" | "merges" | "continues" | "blocked";

export type TaskGraphEdge = {
  /** `<kind>:<from>><to>`, unique in a graph. */
  readonly id: string;
  readonly kind: TaskGraphEdgeKind;
  readonly from: string;
  readonly to: string;
  /** Why, in words ("both change migrations.rs"); null when the kind says it all. */
  readonly why: string | null;
};

export type TaskGraphTask = {
  readonly kind: "task";
  /** The ticket's slug. */
  readonly id: string;
  readonly row: SubjectRow;
  readonly title: string;
  readonly status: TaskStatusKey;
  readonly attention: Attention | undefined;
  readonly pulse: readonly PulseClass[];
  /** How many tasks wait downstream of it, through depends, merges and continues edges. */
  readonly holds: number;
  /** The repository's short name (`overlord`), from its pull request's `owner/name` or its local path; null for none. */
  readonly repo: string | null;
  /** The paths its merge slots declare (`SlotRow.areas`). */
  readonly areas: readonly string[];
  /** Its project key; null for none, and while the API does not serve projects. */
  readonly project: string | null;
};

/** A closed ticket an open one continues, drawn as a ghost at the start of the `continues` edge. */
export type TaskGraphGhost = {
  readonly kind: "ghost";
  readonly id: string;
  readonly title: string;
};

/** What tasks wait on that is not a task: you, the review pool, a CI run, a time. */
export type TaskGraphHub = {
  readonly kind: "hub";
  /** `hub:<clears.kind>:<clears.ref>`. */
  readonly id: string;
  readonly title: string;
  readonly clears: ClearsJson;
  /** How many tasks wait on it. */
  readonly holds: number;
};

export type TaskGraphNode = TaskGraphTask | TaskGraphGhost | TaskGraphHub;

export type TaskGraph = {
  readonly nodes: readonly TaskGraphNode[];
  readonly edges: readonly TaskGraphEdge[];
  readonly byId: ReadonlyMap<string, TaskGraphNode>;
  /** Whether the API serves `Ticket.project`: until it does, Group by offers no Project. */
  readonly hasProjects: boolean;
  /** Project titles by key, from `PanelRead.projects` once served. */
  readonly projectTitles: ReadonlyMap<string, string>;
};

/** The fields the `project-follows` API adds to a ticket and to the panel; absent on an older overlordd. */
type ProjectFields = { readonly project?: string | null; readonly follows?: string | null };
type ProjectsField = {
  readonly projects?: readonly { readonly key: string; readonly title: string }[];
};
type SlotAfter = {
  readonly after?: { readonly slot: number; readonly file?: string; readonly area?: string } | null;
};

/** The short name of a repository: `owner/name` → `name`, a local path → its last segment. */
export function repoName(repo: string): string {
  return repo.replace(/\/+$/u, "").split("/").at(-1) ?? repo;
}

/** A path's last segment, as the graph says a shared file. */
function fileName(path: string): string {
  return path.replace(/\/+$/u, "").split("/").at(-1) ?? path;
}

/** A hub's words, short enough for a label beside a small square. */
export function hubTitle(clears: ClearsJson): string {
  const ref = clears.ref;
  switch (clears.kind) {
    case "hand":
      return ref === null || ref === "user" ? "You" : `${ref}'s call`;
    case "pool-review":
      return "Review pool";
    case "review":
      return ref === null ? "Review" : `${ref}'s review`;
    case "run":
      return ref === null ? "CI run" : `CI run ${ref.split("/").at(-1)}`;
    case "checks":
    case "trunk-checks":
      return ref === null ? "Checks" : `checks on #${ref.split("#").at(-1)}`;
    case "merged":
    case "outside-pr":
      return ref === null ? "A merge" : `${ref.split("/").at(-1)} merges`;
    case "time":
      return ref === null ? "A time" : `until ${clockOf(ref)}`;
    case "window":
      return ref === null ? "A window" : `window ${ref}`;
    case "node":
      return ref === null ? "A node" : `node ${ref}`;
    case "live":
      return ref === null ? "A deploy" : `${ref.slice(0, 7)} live`;
    default:
      return ref === null ? clears.kind : `${clears.kind} ${ref}`;
  }
}

/** `HH:MM` of an ISO time in the reader's zone; the text as it is when it is no time. */
function clockOf(iso: string): string {
  const t = Date.parse(iso);
  if (Number.isNaN(t)) {
    return iso;
  }
  const d = new Date(t);
  return `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
}

/** The repository of a ticket: its first pull request's `owner/name`, else its local checkout. */
function repoOf(row: SubjectRow): string | null {
  const linked = row.subject.links.find((l) => l.repo !== "")?.repo;
  if (linked !== undefined) {
    return repoName(linked);
  }
  return row.subject.repo === null ? null : repoName(row.subject.repo);
}

/** The merge edges of a repository's queues, deduplicated by their pair. */
function mergeEdges(slots: readonly (SlotRow & SlotAfter)[], open: ReadonlySet<string>) {
  const bySlot = new Map(slots.map((s) => [s.slot, s]));
  const out = new Map<string, TaskGraphEdge>();
  const add = (ahead: SlotRow | undefined, behind: SlotRow, why: string | null) => {
    if (ahead === undefined || ahead.slug === behind.slug) {
      return;
    }
    if (!open.has(ahead.slug) || !open.has(behind.slug)) {
      return;
    }
    const id = `merges:${ahead.slug}>${behind.slug}`;
    const had = out.get(id);
    if (had === undefined || (had.why === null && why !== null)) {
      out.set(id, { from: ahead.slug, id, kind: "merges", to: behind.slug, why });
    }
  };
  for (const s of slots) {
    if (s.after != null) {
      const shared = s.after.file ?? s.after.area;
      add(
        bySlot.get(s.after.slot),
        s,
        shared === undefined ? null : `both change ${fileName(shared)}`,
      );
    }
    for (const d of s.depends) {
      add(bySlot.get(d), s, null);
    }
    const prose = /after slot #(\d+)(?::\s*both (?:change|say they touch) (\S+))?/u.exec(s.waiting);
    if (prose !== null) {
      const file = prose[2];
      add(
        bySlot.get(Number(prose[1])),
        s,
        file === undefined ? null : `both change ${fileName(file)}`,
      );
    }
  }
  // Queue order: within one repository's base, a slot right behind one it shares an area with merges after it.
  const queues = new Map<string, SlotRow[]>();
  for (const s of slots) {
    if (s.position === null) {
      continue;
    }
    const key = `${s.repo}#${s.base}`;
    queues.set(key, [...(queues.get(key) ?? []), s]);
  }
  for (const queue of queues.values()) {
    const ordered = queue.toSorted((a, b) => (a.position ?? 0) - (b.position ?? 0));
    for (let i = 1; i < ordered.length; i++) {
      const behind = ordered[i];
      if (behind === undefined) {
        continue;
      }
      for (let j = i - 1; j >= 0; j--) {
        const ahead = ordered[j];
        const shared = ahead?.areas.find((a) => behind.areas.includes(a));
        if (ahead !== undefined && shared !== undefined) {
          add(ahead, behind, `both change ${fileName(shared)}`);
          break;
        }
      }
    }
  }
  return [...out.values()];
}

/** Every task reachable downstream of `id` through task-to-task edges, without `id` itself. */
function downstream(id: string, out: ReadonlyMap<string, readonly string[]>): Set<string> {
  const seen = new Set([id]);
  const stack = [id];
  for (let x = stack.pop(); x !== undefined; x = stack.pop()) {
    for (const z of out.get(x) ?? []) {
      if (!seen.has(z)) {
        seen.add(z);
        stack.push(z);
      }
    }
  }
  seen.delete(id);
  return seen;
}

/**
 * The graph of the open tickets in `rows` (the Tasks page's rows; closed ones are ignored), with the snapshot's cards
 * and merge slots as edges. Hubs, ghosts and edges only ever join open tasks.
 */
export function taskGraphOf(snapshot: Snapshot, rows: readonly SubjectRow[]): TaskGraph {
  const openRows = rows.filter((r) => r.activity !== null);
  const open = new Set(openRows.map((r) => r.subject.slug));
  const edges = new Map<string, TaskGraphEdge>();
  const addEdge = (e: Omit<TaskGraphEdge, "id">) => {
    const id = `${e.kind}:${e.from}>${e.to}`;
    if (!edges.has(id) && e.from !== e.to) {
      edges.set(id, { ...e, id });
    }
  };
  const hubs = new Map<string, { clears: ClearsJson; waiters: Set<string> }>();
  for (const card of snapshot.blockers as readonly BlockerJson[]) {
    if (!open.has(card.slug)) {
      continue;
    }
    if (card.clears.kind === "task" || card.kind === "wait-task") {
      const ref = card.clears.ref ?? card.target;
      if (ref !== null && open.has(ref)) {
        addEdge({ from: ref, kind: "depends", to: card.slug, why: null });
      }
      continue;
    }
    const id = `hub:${card.clears.kind}:${card.clears.ref ?? ""}`;
    const hub = hubs.get(id) ?? { clears: card.clears, waiters: new Set<string>() };
    hub.waiters.add(card.slug);
    hubs.set(id, hub);
  }
  for (const e of mergeEdges(snapshot.status?.merge_slots ?? [], open)) {
    edges.set(e.id, e);
  }
  // Continues: the followed ticket is a ghost while it is closed, the same node when it is still open.
  const subjects = new Map(snapshot.table.subjects.map((s) => [s.slug, s]));
  const ghosts = new Map<string, TaskGraphGhost>();
  let hasProjects = false;
  for (const r of openRows) {
    const fields = r.subject as typeof r.subject & ProjectFields;
    hasProjects ||= "project" in fields;
    const follows = fields.follows ?? null;
    const followed = follows === null ? undefined : subjects.get(follows);
    if (follows === null || followed === undefined) {
      continue;
    }
    if (!open.has(follows)) {
      ghosts.set(follows, { id: follows, kind: "ghost", title: followed.title });
    }
    addEdge({ from: follows, kind: "continues", to: r.subject.slug, why: null });
  }
  for (const [id, hub] of hubs) {
    for (const w of hub.waiters) {
      addEdge({ from: id, kind: "blocked", to: w, why: hubTitle(hub.clears) });
    }
  }
  const out = new Map<string, string[]>();
  for (const e of edges.values()) {
    if (e.kind !== "blocked") {
      out.set(e.from, [...(out.get(e.from) ?? []), e.to]);
    }
  }
  const areas = new Map<string, string[]>();
  for (const s of snapshot.status?.merge_slots ?? []) {
    areas.set(s.slug, [...new Set([...(areas.get(s.slug) ?? []), ...s.areas])]);
  }
  const tasks: TaskGraphTask[] = openRows.map((row) => {
    const slug = row.subject.slug;
    const held = downstream(slug, out);
    return {
      areas: areas.get(slug) ?? [],
      attention: attentionOf(row),
      holds: [...held].filter((s) => open.has(s)).length,
      id: slug,
      kind: "task",
      project: (row.subject as typeof row.subject & ProjectFields).project ?? null,
      pulse: pulseClassesOf(row),
      repo: repoOf(row),
      row,
      status: taskStatusKeyOf(row),
      title: row.subject.title,
    };
  });
  const hubNodes: TaskGraphHub[] = [...hubs].map(([id, hub]) => ({
    clears: hub.clears,
    holds: hub.waiters.size,
    id,
    kind: "hub",
    title: hubTitle(hub.clears),
  }));
  const nodes: TaskGraphNode[] = [...tasks, ...ghosts.values(), ...hubNodes];
  const titles = (snapshot as Snapshot & ProjectsField).projects ?? [];
  return {
    byId: new Map(nodes.map((n) => [n.id, n])),
    edges: [...edges.values()],
    hasProjects,
    nodes,
    projectTitles: new Map(titles.map((p) => [p.key, p.title])),
  };
}

export const GRAPH_GROUPS = ["project", "repo", "files"] as const;
/** What the Graph view clusters by. */
export type GraphGroup = (typeof GRAPH_GROUPS)[number];

export function graphGroupOf(v: unknown): GraphGroup | null {
  return GRAPH_GROUPS.find((g) => g === v) ?? null;
}

export type GraphCluster = {
  /** The key's value (a repository name, a path, a project key). */
  readonly key: string;
  readonly label: string;
  /** Its tasks and ghosts, by id. */
  readonly members: readonly string[];
  /** How many of its tasks need a look, and the loudest of them. */
  readonly loud: number;
  readonly worst: Attention | undefined;
};

export type GraphClusters = {
  /** The named clusters, loudest first, then the largest. */
  readonly clusters: readonly GraphCluster[];
  /** Each task's and ghost's cluster key; absent for an ungrouped one and for hubs. */
  readonly clusterOf: ReadonlyMap<string, string>;
};

const ATTENTION_RANK: Record<Attention, number> = { destructive: 0, info: 2, warn: 1 };

/**
 * The clusters of `graph` by `group`. Repository: each task's repository. Shared files: the area a task shares with the
 * most other tasks (a task sharing none is ungrouped). Project: its project. A ghost joins the cluster of the first task
 * that continues it, so a chain is never split across hulls by a closed ticket.
 */
export function clustersOf(graph: TaskGraph, group: GraphGroup): GraphClusters {
  const tasks = graph.nodes.filter((n): n is TaskGraphTask => n.kind === "task");
  const sharing = new Map<string, number>();
  for (const t of tasks) {
    for (const a of t.areas) {
      sharing.set(a, (sharing.get(a) ?? 0) + 1);
    }
  }
  const keyOf = (t: TaskGraphTask): string | null => {
    switch (group) {
      case "repo":
        return t.repo;
      case "project":
        return t.project;
      case "files": {
        const shared = t.areas
          .filter((a) => (sharing.get(a) ?? 0) >= 2)
          .toSorted((a, b) => (sharing.get(b) ?? 0) - (sharing.get(a) ?? 0) || a.localeCompare(b));
        return shared[0] ?? null;
      }
      default:
        return group satisfies never;
    }
  };
  const labelOf = (key: string): string => {
    switch (group) {
      case "repo":
        return key;
      case "project":
        return graph.projectTitles.get(key) ?? key;
      case "files":
        return fileName(key);
      default:
        return group satisfies never;
    }
  };
  const clusterOf = new Map<string, string>();
  for (const t of tasks) {
    const key = keyOf(t);
    if (key !== null) {
      clusterOf.set(t.id, key);
    }
  }
  for (const e of graph.edges) {
    const target = clusterOf.get(e.to);
    if (
      e.kind === "continues" &&
      graph.byId.get(e.from)?.kind === "ghost" &&
      target !== undefined
    ) {
      if (!clusterOf.has(e.from)) {
        clusterOf.set(e.from, target);
      }
    }
  }
  const members = new Map<string, string[]>();
  for (const [id, key] of clusterOf) {
    members.set(key, [...(members.get(key) ?? []), id]);
  }
  const clusters = [...members].map(([key, ids]): GraphCluster => {
    const loud = ids
      .map((id) => graph.byId.get(id))
      .filter((n): n is TaskGraphTask => n?.kind === "task" && n.attention !== undefined);
    const worst = loud
      .map((n) => n.attention)
      .toSorted((a, b) => ATTENTION_RANK[a ?? "info"] - ATTENTION_RANK[b ?? "info"])[0];
    return { key, label: labelOf(key), loud: loud.length, members: ids, worst };
  });
  return {
    clusterOf,
    clusters: clusters.toSorted(
      (a, b) =>
        (a.worst === undefined ? 3 : ATTENTION_RANK[a.worst]) -
          (b.worst === undefined ? 3 : ATTENTION_RANK[b.worst]) ||
        b.members.length - a.members.length ||
        a.key.localeCompare(b.key),
    ),
  };
}

/** The node and its one-hop neighbours: what a hover lights. */
export function neighboursOf(graph: TaskGraph, id: string): Set<string> {
  const set = new Set([id]);
  for (const e of graph.edges) {
    if (e.from === id) {
      set.add(e.to);
    } else if (e.to === id) {
      set.add(e.from);
    }
  }
  return set;
}

/**
 * The node's whole chain: everything upstream and downstream of it through task-to-task edges, and the hubs any of them
 * waits on. What a pin lights.
 */
export function chainOf(graph: TaskGraph, id: string): Set<string> {
  const set = new Set([id]);
  for (const forward of [true, false]) {
    const stack = [id];
    for (let x = stack.pop(); x !== undefined; x = stack.pop()) {
      for (const e of graph.edges) {
        if (e.kind === "blocked") {
          continue;
        }
        const [a, z] = forward ? [e.from, e.to] : [e.to, e.from];
        if (a === x && !set.has(z)) {
          set.add(z);
          stack.push(z);
        }
      }
    }
  }
  for (const e of graph.edges) {
    if (e.kind === "blocked" && set.has(e.to)) {
      set.add(e.from);
    }
  }
  return set;
}

/**
 * What the layout depends on, as one string: nodes, edges and cluster keys. A snapshot refresh whose signature is
 * unchanged (a status, a progress, an age moved) must not re-heat the simulation.
 */
export function graphSignature(graph: TaskGraph, clusters: GraphClusters): string {
  const nodes = graph.nodes.map((n) => `${n.id}@${clusters.clusterOf.get(n.id) ?? ""}`).toSorted();
  const edges = graph.edges.map((e) => e.id).toSorted();
  return `${nodes.join(",")}|${edges.join(",")}`;
}

/**
 * `graph` without its hubs and the blocked-by edges to them: the phone's graph, where the reason line in the task's
 * sheet says what it waits on.
 */
export function withoutHubs(graph: TaskGraph): TaskGraph {
  const nodes = graph.nodes.filter((n) => n.kind !== "hub");
  return {
    ...graph,
    byId: new Map(nodes.map((n) => [n.id, n])),
    edges: graph.edges.filter((e) => e.kind !== "blocked"),
    nodes,
  };
}
