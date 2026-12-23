import Elk from "elkjs/lib/elk.bundled.js";
import { describe, expect, it } from "vitest";
import { type AtlasLayoutInput, createAtlasLayout, layoutAtlasRegion } from "./atlasLayout";

const input = {
  nodes: [
    { key: "hold", width: 68, height: 44 },
    { key: "left", width: 136, height: 44 },
    { key: "right", width: 136, height: 44 },
    { key: "merge", width: 136, height: 44 },
    { key: "leaf", width: 136, height: 44 },
    { key: "isolated", width: 136, height: 44 },
  ],
  edges: [
    { prerequisite: "hold", waiter: "left" },
    { prerequisite: "hold", waiter: "right" },
    { prerequisite: "hold", waiter: "merge" },
    { prerequisite: "hold", waiter: "leaf" },
    { prerequisite: "left", waiter: "merge" },
    { prerequisite: "right", waiter: "merge" },
  ],
} satisfies Omit<AtlasLayoutInput, "direction">;

function paths(path: string) {
  return path.split(" ").map((command) => {
    const [x, y] = command.slice(1).split(",").map(Number);
    return { x, y };
  });
}

describe("Atlas region layout", () => {
  it.each(["RIGHT", "DOWN"] as const)(
    "routes dependencies through padded, longest-path layers (%s)",
    async (direction) => {
      const elk = new Elk({ algorithms: ["layered"] });
      const geometry = await layoutAtlasRegion({ ...input, direction }, () => elk);
      const nodes = new Map(geometry.nodes.map((node) => [node.key, node]));
      const rankPosition = direction === "RIGHT" ? "x" : "y";
      expect(nodes.get("left")?.[rankPosition]).toBe(nodes.get("right")?.[rankPosition]);
      expect(nodes.get("leaf")?.[rankPosition]).toBe(nodes.get("left")?.[rankPosition]);
      expect(geometry.edges).toHaveLength(input.edges.length);
      for (const { prerequisite, waiter, path } of geometry.edges) {
        const source = nodes.get(prerequisite);
        const target = nodes.get(waiter);
        if (!source || !target) throw new Error("Missing dependency node");
        const points = paths(path);
        const start = points[0];
        const end = points.at(-1);
        expect(points.length).toBeGreaterThanOrEqual(2);
        if (direction === "RIGHT") {
          expect(start?.x).toBeCloseTo(source.x + source.width);
          expect(end?.x).toBeCloseTo(target.x);
          expect(target.x - (source.x + source.width)).toBeGreaterThanOrEqual(34);
        } else {
          expect(start?.y).toBeCloseTo(source.y + source.height);
          expect(end?.y).toBeCloseTo(target.y);
          expect(target.y - (source.y + source.height)).toBeGreaterThanOrEqual(34);
        }
        for (const [i, point] of points.entries()) {
          const next = points[i + 1];
          if (next) expect(point.x === next.x || point.y === next.y).toBe(true);
        }
      }
      for (const node of geometry.nodes) {
        expect(node.x).toBeGreaterThanOrEqual(12);
        expect(node.y).toBeGreaterThanOrEqual(12);
        expect(node.x + node.width).toBeLessThanOrEqual(geometry.width - 12);
        expect(node.y + node.height).toBeLessThanOrEqual(geometry.height - 12);
      }
      const shuffled = await layoutAtlasRegion(
        {
          direction,
          nodes: input.nodes.toReversed(),
          edges: input.edges.toReversed(),
        },
        () => elk,
      );
      expect(shuffled).toEqual(geometry);
    },
  );

  it("packs isolated hit boxes without a worker or a horizontal strip on mobile", async () => {
    const nodes = Array.from({ length: 10 }, (_, index) => ({
      key: String(index),
      width: 136,
      height: 44,
    }));
    const layout = createAtlasLayout();
    try {
      const geometry = await layout.layout({ direction: "DOWN", nodes, edges: [] });
      expect(geometry.width).toBeLessThan(375);
      expect(geometry.nodes).toHaveLength(nodes.length);
      expect(geometry.nodes.every(({ width, height }) => width === 136 && height === 44)).toBe(
        true,
      );
      expect(new Set(geometry.nodes.map(({ x, y }) => `${x},${y}`)).size).toBe(nodes.length);
    } finally {
      layout.dispose();
    }
  });

  it("rejects out-of-budget and unresolvable graphs before acquiring the engine", async () => {
    const layout = createAtlasLayout();
    try {
      const nodes = Array.from({ length: 81 }, (_, index) => ({
        key: String(index),
        width: 136,
        height: 44,
      }));
      await expect(layout.layout({ direction: "RIGHT", nodes, edges: [] })).rejects.toThrow(
        "80 nodes and 120 edges",
      );
      const edges = Array.from({ length: 121 }, (_, index) => ({
        prerequisite: "hold",
        waiter: String(index),
      }));
      await expect(
        layout.layout({ direction: "RIGHT", nodes: input.nodes, edges }),
      ).rejects.toThrow("80 nodes and 120 edges");
      await expect(
        layout.layout({
          direction: "DOWN",
          nodes: input.nodes,
          edges: [{ prerequisite: "unloaded", waiter: "hold" }],
        }),
      ).rejects.toThrow("Invalid Atlas dependency");
    } finally {
      layout.dispose();
    }
  });

  it("does not publish stale geometry after the layout scope is disposed", async () => {
    const layout = createAtlasLayout();
    const outstanding = layout.layout({ ...input, direction: "RIGHT" });
    layout.dispose();
    await expect(outstanding).rejects.toMatchObject({ name: "AbortError" });
    await expect(layout.layout({ ...input, direction: "RIGHT" })).rejects.toMatchObject({
      name: "AbortError",
    });
  });
});
