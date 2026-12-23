import type { ELK, ElkNode } from "elkjs/lib/elk-api.js";

interface AtlasNodeBox {
  key: string;
  width: number;
  height: number;
}

interface AtlasDependency {
  prerequisite: string;
  waiter: string;
}

export interface AtlasLayoutInput {
  direction: "RIGHT" | "DOWN";
  nodes: readonly AtlasNodeBox[];
  edges: readonly AtlasDependency[];
}

export interface AtlasGeometry {
  width: number;
  height: number;
  nodes: readonly (AtlasNodeBox & { x: number; y: number })[];
  edges: readonly (AtlasDependency & { path: string })[];
}

const MAX_NODES = 80;
const MAX_EDGES = 120;
const PADDING = 12;
const GAP = 26;
const EPSILON = 1e-6;

const compare = (a: string, b: string) => (a < b ? -1 : a > b ? 1 : 0);
const positive = (n: number | undefined): n is number =>
  n !== undefined && Number.isFinite(n) && n > 0;
const within = (n: number | undefined, min: number, max: number): n is number =>
  n !== undefined && Number.isFinite(n) && n >= min - EPSILON && n <= max + EPSILON;

/** Compute one region in its own coordinate system, independent of other regions and input order. */
export async function layoutAtlasRegion(
  input: AtlasLayoutInput,
  getEngine: () => ELK | Promise<ELK>,
): Promise<AtlasGeometry> {
  if (input.nodes.length > MAX_NODES || input.edges.length > MAX_EDGES) {
    throw new Error(`Atlas layout is limited to ${MAX_NODES} nodes and ${MAX_EDGES} edges`);
  }
  const ordered = input.nodes.toSorted((a, b) => compare(a.key, b.key));
  const ids = new Map<string, number>();
  for (const [index, node] of ordered.entries()) {
    if (!positive(node.width) || !positive(node.height) || ids.has(node.key)) {
      throw new Error(`Invalid Atlas node box or duplicate key: ${node.key}`);
    }
    ids.set(node.key, index);
  }

  const dependencies = input.edges.toSorted(
    (a, b) => compare(a.prerequisite, b.prerequisite) || compare(a.waiter, b.waiter),
  );
  const linked = new Set<number>();
  const edgePairs = new Set<string>();
  const elkEdges = dependencies.map(({ prerequisite, waiter }, index) => {
    const source = ids.get(prerequisite);
    const target = ids.get(waiter);
    if (source === undefined || target === undefined || source === target) {
      throw new Error(`Invalid Atlas dependency: ${prerequisite} → ${waiter}`);
    }
    const pair = `${source}:${target}`;
    if (edgePairs.has(pair)) {
      throw new Error(`Duplicate Atlas dependency: ${prerequisite} → ${waiter}`);
    }
    edgePairs.add(pair);
    linked.add(source);
    linked.add(target);
    return { id: `e${index}`, sources: [`n${source}:out`], targets: [`n${target}:in`] };
  });

  const down = input.direction === "DOWN";
  let width = 2 * PADDING;
  let height = 2 * PADDING;
  const nodes: AtlasGeometry["nodes"][number][] = [];
  const edges: AtlasGeometry["edges"][number][] = [];
  if (elkEdges.length > 0) {
    const children: ElkNode[] = [];
    for (const [index, box] of ordered.entries()) {
      if (!linked.has(index)) continue;
      const id = `n${index}`;
      children.push({
        id,
        width: box.width,
        height: box.height,
        layoutOptions: { "elk.portConstraints": "FIXED_SIDE" },
        ports: [
          {
            id: `${id}:in`,
            width: 0,
            height: 0,
            layoutOptions: { "elk.port.side": down ? "NORTH" : "WEST" },
          },
          {
            id: `${id}:out`,
            width: 0,
            height: 0,
            layoutOptions: { "elk.port.side": down ? "SOUTH" : "EAST" },
          },
        ],
      });
    }
    const pad = `[top=${PADDING},left=${PADDING},bottom=${PADDING},right=${PADDING}]`;
    const graph: ElkNode = {
      id: "atlas",
      children,
      edges: elkEdges,
      layoutOptions: {
        "elk.algorithm": "layered",
        "elk.direction": input.direction,
        "elk.edgeRouting": "ORTHOGONAL",
        "elk.layered.layering.strategy": "LONGEST_PATH_SOURCE",
        "elk.layered.spacing.nodeNodeBetweenLayers": "34",
        "elk.padding": pad,
        "elk.randomSeed": "1",
        "elk.spacing.componentComponent": String(GAP),
        "elk.spacing.nodeNode": String(GAP),
      },
    };
    const result = await (await getEngine()).layout(graph);
    if (!positive(result.width) || !positive(result.height))
      throw new Error("Invalid Atlas layout bounds");
    width = result.width;
    height = result.height;
    const placed = new Map(result.children?.map((node) => [node.id, node]));
    const boxes = new Map<string, (typeof nodes)[number]>();
    for (const [index, box] of ordered.entries()) {
      if (!linked.has(index)) continue;
      const { x, y } = placed.get(`n${index}`) ?? {};
      if (
        !within(x, PADDING, width - PADDING - box.width) ||
        !within(y, PADDING, height - PADDING - box.height)
      ) {
        throw new Error(`Invalid Atlas position for ${box.key}`);
      }
      const node = { ...box, x, y };
      for (const other of nodes) {
        if (
          x + EPSILON < other.x + other.width &&
          other.x + EPSILON < x + box.width &&
          y + EPSILON < other.y + other.height &&
          other.y + EPSILON < y + box.height
        ) {
          throw new Error(`Atlas node boxes overlap: ${box.key} and ${other.key}`);
        }
      }
      nodes.push(node);
      boxes.set(box.key, node);
    }
    const sections = new Map(result.edges?.map((edge) => [edge.id, edge.sections]));
    for (const [index, dependency] of dependencies.entries()) {
      const { prerequisite, waiter } = dependency;
      const source = boxes.get(prerequisite);
      const target = boxes.get(waiter);
      const routes = sections.get(`e${index}`);
      const route = routes?.[0];
      if (
        !source ||
        !target ||
        routes?.length !== 1 ||
        !route ||
        (down ? source.y + source.height >= target.y : source.x + source.width >= target.x)
      ) {
        throw new Error(`Invalid Atlas route: ${prerequisite} → ${waiter}`);
      }
      const points = [route.startPoint, ...(route.bendPoints ?? []), route.endPoint];
      let path = "";
      let previous: (typeof points)[number] | undefined;
      for (const point of points) {
        const { x, y } = point;
        if (!within(x, 0, width) || !within(y, 0, height)) {
          throw new Error(`Atlas route leaves its region: ${prerequisite} → ${waiter}`);
        }
        if (previous) {
          const vertical = Math.abs(previous.x - x) <= EPSILON;
          const horizontal = Math.abs(previous.y - y) <= EPSILON;
          if (!vertical && !horizontal)
            throw new Error(`Non-orthogonal Atlas route: ${prerequisite} → ${waiter}`);
          for (const node of nodes) {
            if (node === source || node === target) continue;
            const through = vertical
              ? x > node.x + EPSILON &&
                x < node.x + node.width - EPSILON &&
                Math.min(y, previous.y) < node.y + node.height - EPSILON &&
                Math.max(y, previous.y) > node.y + EPSILON
              : y > node.y + EPSILON &&
                y < node.y + node.height - EPSILON &&
                Math.min(x, previous.x) < node.x + node.width - EPSILON &&
                Math.max(x, previous.x) > node.x + EPSILON;
            if (through)
              throw new Error(`Atlas route crosses ${node.key}: ${prerequisite} → ${waiter}`);
          }
        }
        path += `${previous ? " L" : "M"}${x},${y}`;
        previous = point;
      }
      edges.push({ ...dependency, path });
    }
  }

  // Isolates have no rails to route; pack them below the connected graph instead of giving them whole layers.
  const columns = down ? 2 : 4;
  let y = nodes.length ? height - PADDING + GAP : PADDING;
  let x = PADDING;
  let rowHeight = 0;
  let isolates = 0;
  for (const [index, box] of ordered.entries()) {
    if (linked.has(index)) continue;
    nodes.push({ ...box, x, y });
    x += box.width;
    rowHeight = Math.max(rowHeight, box.height);
    width = Math.max(width, x + PADDING);
    height = y + rowHeight + PADDING;
    if (++isolates % columns === 0) {
      y += rowHeight + GAP;
      x = PADDING;
      rowHeight = 0;
    } else x += GAP;
  }
  return { width, height, nodes, edges };
}

export type AtlasLayout = {
  layout(input: AtlasLayoutInput): Promise<AtlasGeometry>;
  dispose(): void;
};

/** Lazily share one same-origin worker across all regions in a mounted Graph scope. */
export function createAtlasLayout(): AtlasLayout {
  let engine: Promise<ELK> | undefined;
  let worker: Worker | undefined;
  let stopped: Error | undefined;
  const pending = new Set<(error: Error) => void>();

  function stop(error: Error) {
    if (stopped) return;
    stopped = error;
    worker?.terminate();
    worker = undefined;
    engine = undefined;
    for (const reject of pending) reject(error);
    pending.clear();
  }

  function getEngine() {
    engine ??= Promise.all([
      import("elkjs/lib/elk-api.js"),
      import("elkjs/lib/elk-worker.min.js?url&no-inline"),
    ]).then(([{ default: Elk }, { default: url }]) => {
      if (stopped) throw stopped;
      const layoutWorker = new Worker(url);
      worker = layoutWorker;
      layoutWorker.addEventListener("error", () => stop(new Error("Atlas layout worker failed")));
      layoutWorker.addEventListener("messageerror", () =>
        stop(new Error("Invalid Atlas layout worker response")),
      );
      return new Elk({ algorithms: ["layered"], workerFactory: () => layoutWorker });
    });
    return engine;
  }

  return {
    layout(input: AtlasLayoutInput): Promise<AtlasGeometry> {
      if (stopped) return Promise.reject(stopped);
      return new Promise((resolve, reject) => {
        pending.add(reject);
        void layoutAtlasRegion(input, getEngine).then(
          (geometry) => {
            if (pending.delete(reject)) resolve(geometry);
          },
          (error: unknown) => {
            if (pending.delete(reject)) reject(error);
          },
        );
      });
    },
    dispose() {
      stop(new DOMException("Atlas layout disposed", "AbortError"));
    },
  };
}
