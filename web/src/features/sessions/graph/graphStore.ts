import { type GraphGroup, graphGroupOf } from "@overlord/core/sessions/taskGraph";
import { browserStore } from "@/lib/storage";
import type { Point } from "./graphLayout";

/** What the Tasks page remembers per workspace about its views: which one shows, and what the graph groups by. */
export type TasksMode = "table" | "graph";

const prefix = (project: string, what: string) => `overlord.tasks.${what}.${project}`;

export function readMode(project: string): TasksMode {
  return browserStore.read(prefix(project, "mode")) === "graph" ? "graph" : "table";
}

export function writeMode(project: string, mode: TasksMode): void {
  browserStore.write(prefix(project, "mode"), mode);
}

export function readGroup(project: string): GraphGroup | null {
  return graphGroupOf(browserStore.read(prefix(project, "graph-group")));
}

export function writeGroup(project: string, group: GraphGroup): void {
  browserStore.write(prefix(project, "graph-group"), group);
}

/** The settled positions of the graph's nodes, kept so a refresh re-heats gently from where they were. */
export function readPositions(project: string): Map<string, Point> {
  const out = new Map<string, Point>();
  try {
    const raw = browserStore.read(prefix(project, "graph-positions"));
    const parsed: unknown = raw === null ? null : JSON.parse(raw);
    if (typeof parsed === "object" && parsed !== null) {
      for (const [id, p] of Object.entries(parsed)) {
        if (Array.isArray(p) && typeof p[0] === "number" && typeof p[1] === "number") {
          out.set(id, { x: p[0], y: p[1] });
        }
      }
    }
  } catch {
    // A corrupt entry is a cold start.
  }
  return out;
}

export function writePositions(
  project: string,
  nodes: readonly { readonly id: string; readonly x: number; readonly y: number }[],
): void {
  const entries = nodes.map((n) => [n.id, [Math.round(n.x), Math.round(n.y)]] as const);
  browserStore.write(
    prefix(project, "graph-positions"),
    JSON.stringify(Object.fromEntries(entries)),
  );
}

export function clearPositions(project: string): void {
  browserStore.write(prefix(project, "graph-positions"), null);
}
