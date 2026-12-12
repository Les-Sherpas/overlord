import type { Snapshot } from "@overlord/api/client/types.gen";
import { snapshotQuery } from "@overlord/api/snapshot";
import { useQuery } from "@tanstack/react-query";
import { type Needs, readNeeds } from "./needs";

/** What waits on the owner, read from the snapshot the shell polls; null until the snapshot is read. */
export function useNeeds(
  project: string,
): { readonly panel: Snapshot; readonly needs: Needs } | null {
  const snapshot = useQuery(snapshotQuery(project));
  if (snapshot.data === undefined) {
    return null;
  }
  return { needs: readNeeds(snapshot.data), panel: snapshot.data };
}
