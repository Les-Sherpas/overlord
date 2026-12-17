import type { BlockerJson } from "@overlord/api/client/types.gen";
import { snapshotQuery } from "@overlord/api/snapshot";
import { useQuery } from "@tanstack/react-query";
import { sortBlockers } from "./blockers";

/** The workspace's open Blockers, oldest first; null until the snapshot has loaded. */
export function useBlockers(project: string): readonly BlockerJson[] | null {
  const panel = useQuery(snapshotQuery(project)).data;
  return panel === undefined ? null : sortBlockers(panel.blockers);
}
