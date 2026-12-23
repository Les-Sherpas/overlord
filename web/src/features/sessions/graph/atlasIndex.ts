import type { AtlasResponse, LinkChecks, Snapshot } from "@overlord/api/client/types.gen";

export type AtlasSnapshot = Extract<AtlasResponse, { kind: "snapshot" }>;
export type AtlasNode =
  | { kind: "task"; key: string; record: AtlasSnapshot["tasks"][number] }
  | { kind: "blockage"; key: string; record: AtlasSnapshot["blockages"][number] };
export type AtlasRelationship = AtlasSnapshot["relationships"][number];
export type AtlasRegion = {
  key: string;
  projects: readonly string[];
  nodes: readonly string[];
  edges: readonly AtlasRelationship[];
};

type Cycle = AtlasSnapshot["cycles"][number];
type Annotation = AtlasSnapshot["annotations"][number];
type LanePosition = { lane: AtlasSnapshot["lanes"][number]; position: number };
type Direction = "upstream" | "downstream";
type Adjacency = ReadonlyMap<string, readonly AtlasRelationship[]>;

export type AtlasIndex = {
  nodes: ReadonlyMap<string, AtlasNode>;
  regions: readonly AtlasRegion[];
  cycles: readonly Cycle[];
  quarantined: readonly AtlasRelationship[];
  upstream: Adjacency;
  downstream: Adjacency;
  cycleByTask: ReadonlyMap<string, Cycle>;
  annotations: ReadonlyMap<string, readonly Annotation[]>;
  pending: ReadonlyMap<string, LanePosition>;
  unlocalizedGap: boolean;
};

export type AtlasTrace = {
  upstream: Set<string>;
  downstream: Set<string>;
  direct: Set<string>;
  relationships: readonly AtlasRelationship[];
  partial: boolean;
  diagnostics: {
    cycles: readonly Cycle[];
    relationships: readonly AtlasRelationship[];
    annotations: readonly Annotation[];
  };
};

function append<T>(map: Map<string, T[]>, key: string, value: T) {
  const existing = map.get(key);
  if (existing) existing.push(value);
  else map.set(key, [value]);
}

function order(a: string, b: string): number {
  return a < b ? -1 : a > b ? 1 : 0;
}

function byPair(a: AtlasRelationship, b: AtlasRelationship): number {
  return order(a.prerequisite, b.prerequisite) || order(a.waiter, b.waiter);
}

function quarantined(cycleByTask: ReadonlyMap<string, Cycle>, edge: AtlasRelationship): boolean {
  return edge.quarantined || cycleByTask.has(edge.prerequisite) || cycleByTask.has(edge.waiter);
}

// Two iterative Kosaraju passes over the usable candidates. Do not use any server-quarantined
// edge to discover another cycle; the server's cycle members are already cut from this graph.
function findCycles(
  nodes: ReadonlyMap<string, AtlasNode>,
  upstream: Adjacency,
  downstream: Adjacency,
  cycleByTask: ReadonlyMap<string, Cycle>,
): Cycle[] {
  const seen = new Set<string>();
  const finished: string[] = [];
  for (const key of nodes.keys()) {
    if (seen.has(key) || cycleByTask.has(key)) continue;
    const stack = [{ key, next: 0 }];
    seen.add(key);
    for (let frame = stack.at(-1); frame; frame = stack.at(-1)) {
      const edge = downstream.get(frame.key)?.[frame.next++];
      if (!edge) {
        finished.push(frame.key);
        stack.pop();
      } else if (!quarantined(cycleByTask, edge) && !seen.has(edge.waiter)) {
        seen.add(edge.waiter);
        stack.push({ key: edge.waiter, next: 0 });
      }
    }
  }
  seen.clear();
  const cycles: Cycle[] = [];
  for (let key = finished.pop(); key !== undefined; key = finished.pop()) {
    if (seen.has(key)) continue;
    const group = [key];
    seen.add(key);
    for (const member of group) {
      for (const edge of upstream.get(member) ?? []) {
        if (quarantined(cycleByTask, edge) || seen.has(edge.prerequisite)) continue;
        seen.add(edge.prerequisite);
        group.push(edge.prerequisite);
      }
    }
    if (
      group.length > 1 ||
      downstream.get(key)?.some((edge) => edge.waiter === key && !quarantined(cycleByTask, edge))
    ) {
      cycles.push({ task_keys: group.sort() });
    }
  }
  return cycles;
}

function regionsOf(index: Pick<AtlasIndex, "nodes" | "upstream" | "downstream" | "cycleByTask">) {
  const { nodes, upstream, downstream, cycleByTask } = index;
  const seen = new Set<string>();
  const regions: AtlasRegion[] = [];
  const isolates = new Map<string, string[]>();
  for (const key of nodes.keys()) {
    if (seen.has(key) || cycleByTask.has(key)) continue;
    const members = [key];
    const edges: AtlasRelationship[] = [];
    const projects = new Set<string>();
    seen.add(key);
    function discover(other: string) {
      if (!seen.has(other)) {
        seen.add(other);
        members.push(other);
      }
    }
    for (const member of members) {
      const node = nodes.get(member);
      if (node?.kind === "task" && node.record.project_key) projects.add(node.record.project_key);
      for (const edge of upstream.get(member) ?? []) {
        if (!quarantined(cycleByTask, edge)) discover(edge.prerequisite);
      }
      for (const edge of downstream.get(member) ?? []) {
        if (quarantined(cycleByTask, edge)) continue;
        edges.push(edge);
        discover(edge.waiter);
      }
    }
    if (edges.length === 0) {
      append(isolates, projects.values().next().value ?? "", key);
    } else {
      members.sort();
      regions.push({
        key: `component:${members[0]}`,
        projects: [...projects].sort(),
        nodes: members,
        edges: edges.sort(byPair),
      });
    }
  }
  for (const [project, members] of isolates) {
    regions.push({
      key: `isolates:${project}`,
      projects: project ? [project] : [],
      nodes: members.sort(),
      edges: [],
    });
  }
  return regions.sort((a, b) => order(a.key, b.key));
}

export function atlasIndex(snapshot: AtlasSnapshot): AtlasIndex {
  const nodes = new Map<string, AtlasNode>();
  for (const record of snapshot.tasks) {
    nodes.set(record.task_key, { kind: "task", key: record.task_key, record });
  }
  for (const record of snapshot.blockages) {
    nodes.set(record.blockage_key, { kind: "blockage", key: record.blockage_key, record });
  }

  const upstream = new Map<string, AtlasRelationship[]>();
  const downstream = new Map<string, AtlasRelationship[]>();
  for (const edge of snapshot.relationships) {
    if (
      edge.bindings.length === 0 ||
      !nodes.has(edge.prerequisite) ||
      nodes.get(edge.waiter)?.kind !== "task"
    ) {
      continue;
    }
    append(upstream, edge.waiter, edge);
    append(downstream, edge.prerequisite, edge);
  }

  const cycleByTask = new Map<string, Cycle>();
  const cycles = [...snapshot.cycles];
  for (const cycle of cycles) {
    for (const key of cycle.task_keys) cycleByTask.set(key, cycle);
  }
  for (const cycle of findCycles(nodes, upstream, downstream, cycleByTask)) {
    cycles.push(cycle);
    for (const key of cycle.task_keys) cycleByTask.set(key, cycle);
  }
  const cut: AtlasRelationship[] = [];
  for (const edges of downstream.values()) {
    for (const edge of edges) {
      if (quarantined(cycleByTask, edge)) cut.push(edge);
    }
  }
  const annotations = new Map<string, Annotation[]>();
  let localGap = cycles.length > 0 || cut.length > 0;
  for (const note of snapshot.annotations) {
    if (!nodes.has(note.task_key)) continue;
    append(annotations, note.task_key, note);
    if (note.direction !== "none") localGap = true;
  }
  const pending = new Map<string, LanePosition>();
  for (const lane of snapshot.lanes) {
    for (const [position, key] of lane.pending.entries()) pending.set(key, { lane, position });
  }
  return {
    nodes,
    regions: regionsOf({ nodes, upstream, downstream, cycleByTask }),
    cycles,
    quarantined: cut.sort(byPair),
    upstream,
    downstream,
    cycleByTask,
    annotations,
    pending,
    unlocalizedGap: snapshot.coverage === "partial" && !localGap,
  };
}

export function atlasTrace(index: AtlasIndex, key: string): AtlasTrace {
  const direct = new Set<string>();
  const relationships = new Set<AtlasRelationship>();
  const diagnosticEdges = new Set<AtlasRelationship>();
  const diagnosticCycles = new Set<Cycle>();
  const annotations = new Set<Annotation>();
  const { nodes, cycleByTask } = index;
  let partial = nodes.has(key) && index.unlocalizedGap;

  function walk(direction: Direction): Set<string> {
    const reached = new Set<string>();
    if (!nodes.has(key)) return reached;
    const queue = [key];
    for (const member of queue) {
      const cycle = cycleByTask.get(member);
      if (cycle) {
        partial = true;
        diagnosticCycles.add(cycle);
      }
      for (const note of index.annotations.get(member) ?? []) {
        if (note.direction === direction || note.direction === "both") {
          partial = true;
          annotations.add(note);
        } else if (note.direction === "none" && member === key) {
          annotations.add(note);
        }
      }
      for (const edge of index[direction].get(member) ?? []) {
        const other = direction === "upstream" ? edge.prerequisite : edge.waiter;
        if (quarantined(cycleByTask, edge)) {
          partial = true;
          diagnosticEdges.add(edge);
          const boundary = cycleByTask.get(other);
          if (boundary) diagnosticCycles.add(boundary);
          continue;
        }
        relationships.add(edge);
        if (direction === "downstream" && member === key) direct.add(other);
        if (other !== key && !reached.has(other)) {
          reached.add(other);
          queue.push(other);
        }
      }
    }
    return reached;
  }

  const upstream = walk("upstream");
  const downstream = walk("downstream");
  for (const cycle of diagnosticCycles) {
    for (const member of cycle.task_keys) {
      for (const edge of index.upstream.get(member) ?? []) diagnosticEdges.add(edge);
      for (const edge of index.downstream.get(member) ?? []) diagnosticEdges.add(edge);
    }
  }
  return {
    upstream,
    downstream,
    direct,
    relationships: [...relationships].sort(byPair),
    partial,
    diagnostics: {
      cycles: [...diagnosticCycles],
      relationships: [...diagnosticEdges].sort(byPair),
      annotations: [...annotations],
    },
  };
}

/** Literal earlier pending and nonpending gates of this task, not the compact drawn spine. */
export function atlasStartGates(index: AtlasIndex, key: string): readonly string[] {
  const pending = index.pending.get(key);
  if (!pending || index.nodes.get(key)?.kind !== "task" || index.cycleByTask.has(key)) return [];
  const cut = new Set<string>();
  for (const edge of index.upstream.get(key) ?? []) {
    if (edge.quarantined) cut.add(edge.prerequisite);
  }
  const gates = new Set<string>();
  function include(prerequisite: string) {
    if (
      prerequisite !== key &&
      !index.cycleByTask.has(prerequisite) &&
      !cut.has(prerequisite) &&
      index.nodes.get(prerequisite)?.kind === "task"
    ) {
      gates.add(prerequisite);
    }
  }
  for (let i = 0; i < pending.position; i++) {
    const prerequisite = pending.lane.pending[i];
    if (prerequisite !== undefined) include(prerequisite);
  }
  for (const prerequisite of pending.lane.nonpending) include(prerequisite);
  return [...gates];
}

type Binding = AtlasRelationship["bindings"][number];
type ChecksSample = { kind: "branch" | "main"; checks: LinkChecks };

/** Match only observations present in the exact owner receipt captured when Atlas was requested. */
export function atlasChecks(
  binding: Binding,
  workspace: string,
  captured: Snapshot | undefined,
  current: Snapshot,
): ChecksSample[] {
  const provenance = binding.provenance;
  if (
    captured !== current ||
    current.table.workspace.key !== workspace ||
    !provenance ||
    !binding.ci_refs?.length
  ) {
    return [];
  }
  const { owner, url } = provenance;
  if (owner.kind !== "task" || owner.workspace !== workspace) return [];
  const ticket = current.table.subjects.find(
    (task) => task.id === owner.display_id && task.slug === owner.id && task.closed === null,
  );
  if (!ticket) return [];

  const samples: ChecksSample[] = [];
  for (const ref of binding.ci_refs) {
    if (ref.owner_display_id !== owner.display_id) continue;
    const link = ticket.links.find((one) => one.link === ref.link_id && one.url === url);
    if (!link) continue;
    const checks =
      ref.phase === "branch"
        ? link.checks
        : ref.sample_key &&
          link.trunk.find(
            (one) =>
              one.kind === "main" && one.sha === ref.sha && one.sample_key === ref.sample_key,
          )?.checks;
    if (checks && checks.head === ref.sha) samples.push({ kind: ref.phase, checks });
  }
  return samples;
}
