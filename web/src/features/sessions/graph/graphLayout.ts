/**
 * The Graph view's layout: the d3-force simulation, the camera that fits it, the soft hulls and the label placement.
 * No DOM and no React, so each part runs under a test. Coordinates are world units; the camera (`View`) maps them to
 * screen pixels, and labels keep their screen size, so their boxes are computed in screen pixels and divided by `k`.
 */

import type {
  GraphClusters,
  TaskGraph,
  TaskGraphEdge,
  TaskGraphNode,
} from "@overlord/core/sessions/taskGraph";
import {
  forceCollide,
  forceLink,
  forceManyBody,
  forceSimulation,
  forceX,
  forceY,
  type Simulation,
  type SimulationLinkDatum,
  type SimulationNodeDatum,
} from "d3-force";

export type SimNode = SimulationNodeDatum & {
  readonly id: string;
  node: TaskGraphNode;
  /** Dot radius in world units: `5 + 3·√holds` for a task, small for a ghost, a square's half side for a hub. */
  readonly r: number;
  /** Its cluster key, or null while ungrouped (and for a hub). */
  cluster: string | null;
  x: number;
  y: number;
};
export type SimLink = SimulationLinkDatum<SimNode> & { readonly edge: TaskGraphEdge };

export type Point = { readonly x: number; readonly y: number };
/** The camera: world → screen is `screen = world · k + (x, y)`. */
export type View = { readonly k: number; readonly x: number; readonly y: number };

export const ZOOM_MIN = 0.3;
export const ZOOM_MAX = 3;
/** The simulation's cooling: it settles in about 110 ticks, under 2 s at 60 fps. */
export const ALPHA_DECAY = 0.06;
/** The heat a quiet snapshot refresh that did change the layout starts from, from the last positions. */
export const ALPHA_REFRESH = 0.3;
/** The heat a Group by change starts from. */
export const ALPHA_RECLUSTER = 0.9;
export const ALPHA_DRAG = 0.25;
/** Ticks that settle a graph from a cold start, more than it needs. */
export const SETTLE_TICKS = 160;

export function radiusOf(node: TaskGraphNode): number {
  switch (node.kind) {
    case "task":
      return 5 + 3 * Math.sqrt(node.holds);
    case "ghost":
      return 4;
    case "hub":
      return 4 + 1.5 * Math.sqrt(node.holds);
    default:
      return node satisfies never;
  }
}

/** Where each cluster sits: the named ones on an ellipse around the middle, the loudest at the top left. */
export function clusterCenters(
  clusters: GraphClusters,
  size: { readonly width: number; readonly height: number },
  tasks: number,
  phone: boolean,
): Map<string, Point> {
  const centers = new Map<string, Point>();
  if (phone) {
    // One column, each cluster under the one before it, as tall as its members need.
    let y = 0;
    for (const c of clusters.clusters) {
      const h = 60 + 52 * Math.sqrt(c.members.length);
      centers.set(c.key, { x: 0, y: y + h / 2 + 150 });
      y += h + 50;
    }
    return centers;
  }
  const radius = (tasks > 30 ? 150 : 120) + 34 * Math.sqrt(tasks);
  const wide = size.width / size.height > 1.2 ? 1.2 : 1;
  clusters.clusters.forEach((c, i) => {
    const a = -Math.PI * 0.75 + (i / Math.max(1, clusters.clusters.length)) * Math.PI * 2;
    centers.set(c.key, { x: Math.cos(a) * radius * wide, y: Math.sin(a) * radius * 1.05 });
  });
  return centers;
}

export type Layout = {
  readonly nodes: readonly SimNode[];
  readonly links: readonly SimLink[];
  readonly sim: Simulation<SimNode, SimLink>;
  /** Moves the cluster targets to `clusters` (a Group by change); the caller re-heats. */
  regroup(clusters: GraphClusters): void;
  /** The radius, from its members' centroid, inside which a cluster's hull sits: what outsiders are kept out of. */
  hullRadius(key: string): number;
};

const CHARGE_CAP = 320;

/**
 * A simulation of `graph`, stopped: repulsion stronger for big dots, springs per edge kind (merges tight, depends and
 * continues at the same length, blocked-by weak), a pull to the node's cluster centre, collision, and an exclusion that
 * keeps every node outside the hulls it is not a member of. Seeded and deterministic: a node starts at its persisted
 * position, else on a spiral around its cluster's centre.
 */
export function createLayout(
  graph: TaskGraph,
  clusters: GraphClusters,
  opts: {
    readonly width: number;
    readonly height: number;
    readonly phone: boolean;
    readonly positions?: ReadonlyMap<string, Point>;
  },
): Layout {
  let centers = clusterCenters(
    clusters,
    opts,
    graph.nodes.filter((n) => n.kind === "task").length,
    opts.phone,
  );
  const tasks = graph.nodes.filter((n) => n.kind === "task").length;
  const nodes: SimNode[] = graph.nodes.map((node, i) => {
    const cluster = clusters.clusterOf.get(node.id) ?? null;
    const c = (cluster === null ? undefined : centers.get(cluster)) ?? { x: 0, y: 0 };
    const kept = opts.positions?.get(node.id);
    const a = i * 2.39996;
    const rr = 10 * Math.sqrt((i % 12) + 1);
    return {
      cluster,
      id: node.id,
      node,
      r: radiusOf(node),
      x: kept?.x ?? c.x + rr * Math.cos(a),
      y: kept?.y ?? c.y + rr * Math.sin(a),
    };
  });
  const byId = new Map(nodes.map((n) => [n.id, n]));
  const links: SimLink[] = graph.edges.flatMap((edge) => {
    const source = byId.get(edge.from);
    const target = byId.get(edge.to);
    return source === undefined || target === undefined ? [] : [{ edge, source, target }];
  });
  const hubTarget = (n: SimNode): Point => {
    const ts = links
      .filter((l) => (l.source as SimNode).id === n.id)
      .map((l) => l.target as SimNode);
    return ts.length === 0
      ? { x: 0, y: 0 }
      : {
          x: ts.reduce((s, t) => s + t.x, 0) / ts.length,
          y: ts.reduce((s, t) => s + t.y, 0) / ts.length - 40,
        };
  };
  const targetOf = (n: SimNode): Point =>
    n.cluster === null
      ? n.node.kind === "hub"
        ? hubTarget(n)
        : { x: 0, y: 0 }
      : (centers.get(n.cluster) ?? { x: 0, y: 0 });
  const pull = (n: SimNode, named: number): number =>
    n.cluster === null ? (n.node.kind === "hub" ? 0.02 : 0.04) : opts.phone ? named * 2.5 : named;
  const hullRadii = new Map<string, number>();
  const sim = forceSimulation<SimNode, SimLink>(nodes)
    .force(
      "charge",
      forceManyBody<SimNode>()
        .strength((n) => (n.node.kind === "hub" ? -60 : -110 - n.r * 6))
        .distanceMax(CHARGE_CAP),
    )
    .force(
      "link",
      forceLink<SimNode, SimLink>(links)
        .id((n) => n.id)
        .distance((l) => (l.edge.kind === "blocked" ? 70 : l.edge.kind === "merges" ? 46 : 56))
        .strength((l) => (l.edge.kind === "blocked" ? 0.06 : l.edge.kind === "merges" ? 0.7 : 0.5)),
    )
    .force(
      "x",
      forceX<SimNode>((n) => targetOf(n).x).strength((n) => pull(n, 0.12)),
    )
    .force(
      "y",
      forceY<SimNode>((n) => targetOf(n).y).strength((n) => pull(n, 0.12)),
    )
    .force(
      "collide",
      forceCollide<SimNode>((n) => n.r + (opts.phone ? 20 : tasks > 30 ? 9 : 13)).strength(0.9),
    )
    .force("exclude", () => {
      if (opts.phone) {
        return;
      }
      const members = new Map<string, SimNode[]>();
      for (const n of nodes) {
        if (n.cluster !== null) {
          members.set(n.cluster, [...(members.get(n.cluster) ?? []), n]);
        }
      }
      for (const [key, ms] of members) {
        const cx = ms.reduce((a, m) => a + m.x, 0) / ms.length;
        const cy = ms.reduce((a, m) => a + m.y, 0) / ms.length;
        // The hull's reach: what its members need packed together, or how far they spread, whichever is more, but never
        // more than 1.6 times the packing: an outsider pushing a member out must not widen the hull it is pushed from.
        const packed = Math.sqrt(ms.reduce((a, m) => a + (m.r + 13) ** 2, 0) / 0.6);
        const spread = Math.max(...ms.map((m) => Math.hypot(m.x - cx, m.y - cy) + m.r));
        const rad = Math.min(Math.max(packed, spread), packed * 1.6) + HULL_PAD;
        hullRadii.set(key, rad);
        for (const n of nodes) {
          if (n.cluster === key) {
            continue;
          }
          // A projection, not a push: an outsider is moved to the hull's edge plus its own radius and a margin, so it
          // never rests on the line (a node there reads as a member) and the force cannot feed on itself. Ungrouped
          // tasks are outsiders of every hull.
          const reach = rad + n.r + EDGE_MARGIN;
          const dx = n.x - cx;
          const dy = n.y - cy;
          const d = Math.hypot(dx, dy) || 1;
          if (d < reach) {
            n.x += (dx / d) * (reach - d) * EXCLUDE_STRENGTH;
            n.y += (dy / d) * (reach - d) * EXCLUDE_STRENGTH;
          }
        }
      }
    })
    .alphaDecay(ALPHA_DECAY)
    .stop();
  return {
    hullRadius: (key) => hullRadii.get(key) ?? 0,
    links,
    nodes,
    regroup(next) {
      centers = clusterCenters(next, opts, tasks, opts.phone);
      for (const n of nodes) {
        n.cluster = next.clusterOf.get(n.id) ?? null;
      }
    },
    sim,
  };
}

/** The room a hull keeps around its members, beyond the members' own spread. */
const HULL_PAD = 30;
/** The clear band an outsider keeps from a hull's edge. */
const EDGE_MARGIN = 14;
/** The share of an outsider's overlap with a hull undone per tick. */
const EXCLUDE_STRENGTH = 0.5;

/** Settles `layout` in place, without drawing. */
export function settle(layout: Layout, ticks = SETTLE_TICKS): void {
  for (let i = 0; i < ticks; i++) {
    layout.sim.tick();
  }
}

/** Runs `settle` on a copy of the positions and restores them: where the graph will rest, for the camera to fit. */
export function restingPoints(layout: Layout, ticks = SETTLE_TICKS): Point[] {
  const saved = layout.nodes.map((n) => ({ vx: n.vx, vy: n.vy, x: n.x, y: n.y }));
  const alpha = layout.sim.alpha();
  settle(layout, ticks);
  const rest = layout.nodes.map((n) => ({ x: n.x, y: n.y }));
  layout.nodes.forEach((n, i) => {
    const s = saved[i];
    if (s !== undefined) {
      n.x = s.x;
      n.y = s.y;
      n.vx = s.vx ?? 0;
      n.vy = s.vy ?? 0;
    }
  });
  layout.sim.alpha(alpha);
  return rest;
}

/** The camera that fits `points` (dots of the given radii) in `width × height`, leaving room for labels at the sides. */
export function fitView(
  points: readonly { readonly x: number; readonly y: number; readonly r: number }[],
  size: { readonly width: number; readonly height: number },
  phone: boolean,
): View {
  if (points.length === 0) {
    return { k: 1, x: size.width / 2, y: size.height / 2 };
  }
  const x0 = Math.min(...points.map((p) => p.x - p.r));
  const x1 = Math.max(...points.map((p) => p.x + p.r));
  const y0 = Math.min(...points.map((p) => p.y - p.r));
  const y1 = Math.max(...points.map((p) => p.y + p.r));
  const mx = phone ? 70 : 190;
  const mt = 56;
  const mb = 24;
  const k = Math.max(
    ZOOM_MIN,
    phone
      ? Math.min(1, (size.width - 2 * mx) / Math.max(1, x1 - x0))
      : Math.min(
          1.4,
          (size.width - 2 * mx) / Math.max(1, x1 - x0),
          (size.height - mt - mb) / Math.max(1, y1 - y0),
        ),
  );
  // Labels keep their screen size, so their margins are screen pixels: solve for the world box with them.
  const wx0 = x0 - mx / k;
  const wx1 = x1 + mx / k;
  const wy0 = y0 - mt / k;
  const wy1 = y1 + mb / k;
  return {
    k,
    x: size.width / 2 - ((wx0 + wx1) / 2) * k,
    y: phone ? mt - y0 * k : size.height / 2 - ((wy0 + wy1) / 2) * k,
  };
}

/** `view` zoomed by `factor` about the screen point `at`, clamped to the zoom range. */
export function zoomAbout(view: View, factor: number, at: Point): View {
  const k = Math.max(ZOOM_MIN, Math.min(ZOOM_MAX, view.k * factor));
  return { k, x: at.x - ((at.x - view.x) * k) / view.k, y: at.y - ((at.y - view.y) * k) / view.k };
}

/** The world point under a screen point. */
export function toWorld(view: View, screen: Point): Point {
  return { x: (screen.x - view.x) / view.k, y: (screen.y - view.y) / view.k };
}

export function toScreen(view: View, world: Point): Point {
  return { x: world.x * view.k + view.x, y: world.y * view.k + view.y };
}

function cross(o: readonly number[], a: readonly number[], b: readonly number[]): number {
  return (
    ((a[0] ?? 0) - (o[0] ?? 0)) * ((b[1] ?? 0) - (o[1] ?? 0)) -
    ((a[1] ?? 0) - (o[1] ?? 0)) * ((b[0] ?? 0) - (o[0] ?? 0))
  );
}

/** The convex hull of `pts`, counter-clockwise. */
export function convexHull(pts: readonly (readonly [number, number])[]): [number, number][] {
  if (pts.length < 3) {
    return pts.map((p) => [p[0], p[1]]);
  }
  const sorted = pts.toSorted((a, b) => a[0] - b[0] || a[1] - b[1]);
  const half = (list: readonly (readonly [number, number])[]) => {
    const h: (readonly [number, number])[] = [];
    for (const p of list) {
      while (h.length >= 2) {
        const a = h.at(-2);
        const b = h.at(-1);
        if (a === undefined || b === undefined || cross(a, b, p) > 0) {
          break;
        }
        h.pop();
      }
      h.push(p);
    }
    return h.slice(0, -1);
  };
  return [...half(sorted), ...half(sorted.toReversed())].map((p) => [p[0], p[1]]);
}

/** A soft hull: each member a circle of its radius plus `pad`, hulled, as an SVG path ("" for no members). */
export function hullPath(
  members: readonly { readonly x: number; readonly y: number; readonly r: number }[],
  pad: number,
): string {
  const pts: [number, number][] = [];
  for (const m of members) {
    for (let a = 0; a < 12; a++) {
      pts.push([
        m.x + Math.cos((a * Math.PI) / 6) * (m.r + pad),
        m.y + Math.sin((a * Math.PI) / 6) * (m.r + pad),
      ]);
    }
  }
  const h = convexHull(pts);
  return h.length === 0
    ? ""
    : `M${h.map((p) => `${p[0].toFixed(1)} ${p[1].toFixed(1)}`).join(" L")} Z`;
}

export type Box = {
  readonly x: number;
  readonly y: number;
  readonly w: number;
  readonly h: number;
};

export type LabelRequest = {
  readonly id: string;
  readonly x: number;
  readonly y: number;
  readonly r: number;
  /** Text width in screen pixels. */
  readonly width: number;
  /** Lower places first. */
  readonly priority: number;
  /** Placed even where it overlaps: attention labels are never hidden. */
  readonly always: boolean;
};

export type LabelSlot = {
  readonly x: number;
  readonly y: number;
  readonly anchor: "start" | "middle" | "end";
};

/** Screen height of a label line. */
export const LABEL_HEIGHT = 14;

/**
 * Label slots by priority: each at the right of its dot, else at the left, below or above it, the first that overlaps
 * no earlier label, no hull header (`obstacles`) and no dot. A label with no free slot is hidden (absent from the result)
 * unless it is `always`, which takes the slot inside the view that overlaps the fewest. `view` is the visible world rectangle's x range and top; `k`
 * the camera zoom: a label's box is `width / k` wide in world units.
 */
export function placeLabels({
  requests,
  dots,
  obstacles,
  view,
  k,
}: {
  readonly requests: readonly LabelRequest[];
  readonly dots: readonly {
    readonly id: string;
    readonly x: number;
    readonly y: number;
    readonly r: number;
  }[];
  readonly obstacles: readonly Box[];
  readonly view: { readonly x0: number; readonly x1: number; readonly y0: number };
  readonly k: number;
}): Map<string, LabelSlot> {
  const placed: Box[] = [...obstacles];
  const out = new Map<string, LabelSlot>();
  const h = LABEL_HEIGHT / k;
  /** How many placed boxes and foreign dots `b` overlaps. */
  const hits = (b: Box, self: string): number =>
    placed.filter((p) => b.x < p.x + p.w && p.x < b.x + b.w && b.y < p.y + p.h && p.y < b.y + b.h)
      .length +
    dots.filter(
      (d) =>
        d.id !== self &&
        d.x + d.r > b.x &&
        d.x - d.r < b.x + b.w &&
        d.y + d.r > b.y &&
        d.y - d.r < b.y + b.h,
    ).length;
  for (const req of requests.toSorted((a, z) => a.priority - z.priority || z.r - a.r)) {
    const w = req.width / k;
    const gap = req.r + 6 / k;
    const slots: { box: Box; slot: LabelSlot }[] = [
      {
        box: { h, w, x: req.x + gap, y: req.y - h / 2 },
        slot: { anchor: "start", x: req.x + gap, y: req.y + h * 0.3 },
      },
      {
        box: { h, w, x: req.x - gap - w, y: req.y - h / 2 },
        slot: { anchor: "end", x: req.x - gap, y: req.y + h * 0.3 },
      },
      {
        box: { h, w, x: req.x - w / 2, y: req.y + gap },
        slot: { anchor: "middle", x: req.x, y: req.y + gap + h * 0.8 },
      },
      {
        box: { h, w, x: req.x - w / 2, y: req.y - gap - h },
        slot: { anchor: "middle", x: req.x, y: req.y - gap - h * 0.2 },
      },
    ];
    const inView = (b: Box) =>
      b.x > view.x0 + 4 / k && b.x + b.w < view.x1 - 4 / k && b.y > view.y0;
    const shown = slots.filter((s) => inView(s.box));
    const pick =
      shown.find((s) => hits(s.box, req.id) === 0) ??
      (req.always
        ? (shown.toSorted((a, b) => hits(a.box, req.id) - hits(b.box, req.id))[0] ?? slots[0])
        : undefined);
    if (pick !== undefined) {
      out.set(req.id, pick.slot);
      placed.push(pick.box);
    }
  }
  return out;
}

/**
 * Where the hover card goes, in screen pixels: beside the hovered dot, the side away from the neighbours it lights
 * first, then the other side, then above or below, each in three alignments. A candidate covering no dot it must keep
 * clear (`keepClear`: the pinned dot, the lit neighbours) and nothing it should avoid (`avoid`: hull headers) wins;
 * else the one covering the least, a covered dot weighing far more than a covered header.
 */
export function placeCard({
  dot,
  card,
  bounds,
  keepClear,
  avoid = [],
  awayFrom,
}: {
  readonly dot: { readonly x: number; readonly y: number; readonly r: number };
  readonly card: { readonly w: number; readonly h: number };
  readonly bounds: { readonly w: number; readonly h: number };
  readonly keepClear: readonly Box[];
  readonly avoid?: readonly Box[];
  /** The centre of the neighbours the card should sit away from; null for none. */
  readonly awayFrom: Point | null;
}): Point {
  const gap = dot.r + 16;
  const clampX = (x: number) => Math.max(8, Math.min(bounds.w - card.w - 8, x));
  const clampY = (y: number) => Math.max(8, Math.min(bounds.h - card.h - 8, y));
  const rows = [dot.y - card.h / 2, dot.y - 12, dot.y + 12 - card.h];
  const columns = [dot.x - card.w / 2, dot.x - 12, dot.x + 12 - card.w];
  const right = rows.map((y) => ({ x: dot.x + gap, y: clampY(y) }));
  const left = rows.map((y) => ({ x: dot.x - gap - card.w, y: clampY(y) }));
  const above = columns.map((x) => ({ x: clampX(x), y: dot.y - gap - card.h }));
  const below = columns.map((x) => ({ x: clampX(x), y: dot.y + gap }));
  const preferLeft = awayFrom !== null && awayFrom.x > dot.x;
  const all = preferLeft
    ? [...left, ...right, ...above, ...below]
    : [...right, ...left, ...above, ...below];
  const inside = all.filter(
    (c) => c.x >= 8 && c.x + card.w <= bounds.w - 8 && c.y >= 8 && c.y + card.h <= bounds.h - 8,
  );
  const area = (c: Point, boxes: readonly Box[]) =>
    boxes.reduce((sum, b) => {
      const ox = Math.min(c.x + card.w, b.x + b.w) - Math.max(c.x, b.x);
      const oy = Math.min(c.y + card.h, b.y + b.h) - Math.max(c.y, b.y);
      return sum + (ox > 0 && oy > 0 ? ox * oy : 0);
    }, 0);
  const cost = (c: Point) => area(c, keepClear) * 1000 + area(c, avoid);
  const pool = inside.length === 0 ? all : inside;
  const best = pool.find((c) => cost(c) === 0) ?? pool.toSorted((a, b) => cost(a) - cost(b))[0];
  return best === undefined
    ? { x: clampX(dot.x + gap), y: clampY(dot.y) }
    : { x: clampX(best.x), y: clampY(best.y) };
}
