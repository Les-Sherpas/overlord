import { browserStore } from "@/lib/storage";

/** The URL values are unchanged: `graph` now opens Dependency Atlas. */
export type TasksMode = "table" | "graph";

const prefix = (project: string, what: string) => `overlord.tasks.${what}.${project}`;

export function readMode(project: string): TasksMode | undefined {
  const saved = browserStore.read(prefix(project, "mode"));
  return saved === "graph" || saved === "table" ? saved : undefined;
}

export function writeMode(project: string, mode: TasksMode): void {
  browserStore.write(prefix(project, "mode"), mode);
}
