import { shown as flagOn, snapshotQuery } from "@overlord/api/snapshot";
import { useQuery } from "@tanstack/react-query";

/** Whether the workspace turned the experimental Agentation panel on (`panel.section.agentation`); off until it says so. */
export function useAgentationOn(project: string): boolean {
  return (
    useQuery({
      ...snapshotQuery(project),
      select: (snapshot) => flagOn(snapshot, "agentation", false),
    }).data === true
  );
}
