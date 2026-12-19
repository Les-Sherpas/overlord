import { panelRows } from "@overlord/core/sessions/rows";
import { clustersOf, taskGraphOf } from "@overlord/core/sessions/taskGraph";
import { describe, expect, it } from "vitest";
import { graphSnapshot } from "./fixtures";
import {
  type Box,
  createLayout,
  fitView,
  type LabelRequest,
  placeCard,
  placeLabels,
  restingPoints,
  settle,
  toScreen,
  toWorld,
  zoomAbout,
} from "./graphLayout";

const SIZE = { height: 700, width: 1100 };

function layoutOf(n: 10 | 30 | 60, group: "repo" | "files" = "repo", projects = false) {
  const snapshot = graphSnapshot(n, { projects });
  const graph = taskGraphOf(snapshot, panelRows(snapshot));
  const clusters = clustersOf(graph, group);
  return { clusters, graph, layout: createLayout(graph, clusters, { ...SIZE, phone: false }) };
}

const overlap = (a: Box, b: Box) =>
  a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;

describe("the simulation", () => {
  it("settles to the same positions every run: it is seeded, not random", () => {
    const a = layoutOf(30).layout;
    const b = layoutOf(30).layout;
    settle(a);
    settle(b);
    expect(a.nodes.map((n) => [Math.round(n.x), Math.round(n.y)])).toEqual(
      b.nodes.map((n) => [Math.round(n.x), Math.round(n.y)]),
    );
  });

  it("holds a merge chain tighter than a task and its unrelated neighbour", () => {
    const { layout } = layoutOf(30);
    settle(layout);
    const at = (id: string) => layout.nodes.find((n) => n.id === id);
    const a = at("slot-claims-api");
    const b = at("ticket-follows-column");
    expect(a && b && Math.hypot(a.x - b.x, a.y - b.y)).toBeLessThan(120);
  });

  it("keeps ungrouped tasks off every hull's edge, at 30 and at 60 tasks", () => {
    for (const n of [30, 60] as const) {
      const { layout, clusters } = layoutOf(n, "files");
      settle(layout);
      for (const free of layout.nodes.filter((m) => m.cluster === null && m.node.kind === "task")) {
        for (const c of clusters.clusters) {
          const ms = layout.nodes.filter((m) => m.cluster === c.key);
          const cx = ms.reduce((s, m) => s + m.x, 0) / ms.length;
          const cy = ms.reduce((s, m) => s + m.y, 0) / ms.length;
          const reach = layout.hullRadius(c.key);
          // clear of the hull's reach: not inside it and not resting on its line
          expect(Math.hypot(free.x - cx, free.y - cy) - free.r).toBeGreaterThanOrEqual(reach - 1);
        }
      }
    }
  });

  it("measures where the graph rests without moving it", () => {
    const { layout } = layoutOf(30);
    const before = layout.nodes.map((n) => [n.x, n.y]);
    const rest = restingPoints(layout);
    expect(layout.nodes.map((n) => [n.x, n.y])).toEqual(before);
    expect(rest).toHaveLength(layout.nodes.length);
    expect(rest.some((p, i) => p.x !== before[i]?.[0])).toBe(true);
  });

  it("starts a node at its remembered position", () => {
    const snapshot = graphSnapshot(10);
    const graph = taskGraphOf(snapshot, panelRows(snapshot));
    const first = graph.nodes[0];
    const layout = createLayout(graph, clustersOf(graph, "repo"), {
      ...SIZE,
      phone: false,
      positions: new Map([[first?.id ?? "", { x: 12, y: 34 }]]),
    });
    expect([layout.nodes[0]?.x, layout.nodes[0]?.y]).toEqual([12, 34]);
  });

  it("lays a phone in one column: every cluster centre on one vertical line", () => {
    const snapshot = graphSnapshot(30);
    const graph = taskGraphOf(snapshot, panelRows(snapshot));
    const layout = createLayout(graph, clustersOf(graph, "repo"), { ...SIZE, phone: true });
    settle(layout);
    const xs = layout.nodes.map((n) => n.x);
    expect(Math.max(...xs) - Math.min(...xs)).toBeLessThan(SIZE.width / 2);
  });
});

describe("the camera", () => {
  it("fits every dot inside the canvas", () => {
    const { layout } = layoutOf(60);
    settle(layout);
    const v = fitView(layout.nodes, SIZE, false);
    for (const n of layout.nodes) {
      const p = toScreen(v, n);
      expect(p.x).toBeGreaterThan(0);
      expect(p.x).toBeLessThan(SIZE.width);
      expect(p.y).toBeGreaterThan(0);
      expect(p.y).toBeLessThan(SIZE.height);
    }
  });

  it("zooms about the cursor: the world point under it stays put, within the zoom range", () => {
    const v = { k: 1, x: 100, y: 50 };
    const at = { x: 400, y: 300 };
    const z = zoomAbout(v, 2, at);
    const before = toWorld(v, at);
    const after = toWorld(z, at);
    expect(after.x).toBeCloseTo(before.x);
    expect(after.y).toBeCloseTo(before.y);
    expect(zoomAbout(v, 100, at).k).toBe(3);
    expect(zoomAbout(v, 0.001, at).k).toBe(0.3);
  });
});

describe("label placement", () => {
  const req = (
    id: string,
    at: readonly [number, number],
    priority: number,
    always = false,
  ): LabelRequest => ({
    always,
    id,
    priority,
    r: 6,
    width: 120,
    x: at[0],
    y: at[1],
  });
  const view = { x0: 0, x1: 1000, y0: 0 };

  it("never overlaps two labels: the lower priority one goes to the other side or is hidden", () => {
    const requests = [req("a", [300, 200], 3), req("b", [330, 205], 5)];
    const dots = requests.map((r) => ({ id: r.id, r: r.r, x: r.x, y: r.y }));
    const slots = placeLabels({ dots, k: 1, obstacles: [], requests, view });
    const boxes = [...slots].map(([id, s]) => {
      const r = requests.find((q) => q.id === id) as LabelRequest;
      return { h: 14, w: r.width, x: s.anchor === "start" ? s.x : s.x - r.width, y: s.y - 11 };
    });
    for (let i = 0; i < boxes.length; i++) {
      for (let j = i + 1; j < boxes.length; j++) {
        expect(overlap(boxes[i] as Box, boxes[j] as Box)).toBe(false);
      }
    }
    expect(slots.has("a")).toBe(true);
  });

  it("always places an attention label, even where it has to overlap", () => {
    const requests = [req("a", [300, 200], 1), req("b", [300, 200], 2, true)];
    const dots = requests.map((r) => ({ id: r.id, r: r.r, x: r.x, y: r.y }));
    const slots = placeLabels({ dots, k: 1, obstacles: [], requests, view });
    expect(slots.has("b")).toBe(true);
  });

  it("hides a quiet label that has no free slot", () => {
    const requests = [req("a", [300, 200], 1), req("b", [300, 200], 5)];
    const dots = requests.map((r) => ({ id: r.id, r: r.r, x: r.x, y: r.y }));
    const wall: Box = { h: 40, w: 600, x: 0, y: 180 };
    const slots = placeLabels({
      dots,
      k: 1,
      obstacles: [wall],
      requests: [requests[1] as LabelRequest],
      view,
    });
    expect(slots.has("b")).toBe(false);
    expect(slots.size).toBe(0);
  });

  it("keeps a label off a dot that sits where it would go", () => {
    const requests = [req("a", [300, 200], 1)];
    const dots = [
      { id: "a", r: 6, x: 300, y: 200 },
      { id: "z", r: 8, x: 330, y: 200 },
    ];
    const slots = placeLabels({ dots, k: 1, obstacles: [], requests, view });
    expect(slots.get("a")?.anchor).toBe("end");
  });
});

describe("the hover card", () => {
  const card = { h: 140, w: 256 };
  const bounds = { h: 700, w: 1100 };
  const covers = (at: { x: number; y: number }, b: Box) =>
    overlap({ h: card.h, w: card.w, x: at.x, y: at.y }, b);

  it("sits beside the dot, clear of the pinned dot and every lit neighbour", () => {
    const dot = { r: 8, x: 500, y: 300 };
    const pinned: Box = { h: 28, w: 28, x: 524, y: 286 };
    const neighbour: Box = { h: 28, w: 28, x: 470, y: 420 };
    const at = placeCard({
      awayFrom: { x: 600, y: 300 },
      bounds,
      card,
      dot,
      keepClear: [pinned, neighbour],
    });
    expect(covers(at, pinned)).toBe(false);
    expect(covers(at, neighbour)).toBe(false);
    expect(
      overlap({ h: card.h, w: card.w, x: at.x, y: at.y }, { h: 16, w: 16, x: 492, y: 292 }),
    ).toBe(false);
  });

  it("keeps inside the canvas at an edge", () => {
    const at = placeCard({
      awayFrom: null,
      bounds,
      card,
      dot: { r: 8, x: 1090, y: 690 },
      keepClear: [],
    });
    expect(at.x + card.w).toBeLessThanOrEqual(bounds.w);
    expect(at.y + card.h).toBeLessThanOrEqual(bounds.h);
    expect(at.x).toBeGreaterThanOrEqual(0);
  });

  it("goes to the side away from the neighbours it lights", () => {
    const dot = { r: 8, x: 500, y: 300 };
    const right = placeCard({ awayFrom: { x: 400, y: 300 }, bounds, card, dot, keepClear: [] });
    const left = placeCard({ awayFrom: { x: 600, y: 300 }, bounds, card, dot, keepClear: [] });
    expect(right.x).toBeGreaterThan(dot.x);
    expect(left.x + card.w).toBeLessThan(dot.x);
  });
});
