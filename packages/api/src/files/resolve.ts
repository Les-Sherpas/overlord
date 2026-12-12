import { useQuery } from "@tanstack/react-query";
import { postApiFilesResolve } from "../client/sdk.gen";
import type { ResolvedFiles } from "../client/types.gen";

/** A path overlordd says may be opened: what the session wrote, where it leads, the line it names, its kind and size. */
export type ResolvedFile = ResolvedFiles["files"][number];

/**
 * The candidates `paths` of one session's message, resolved in one call (`POST /api/files/resolve`) and cached a minute;
 * nothing asked until `enabled`. `paths` is sorted, so the same set in another order is the same read.
 */
export function useResolvedFiles(
  session: string,
  project: string | undefined,
  paths: readonly string[],
  enabled: boolean,
) {
  const sorted = [...paths].sort();
  return useQuery({
    enabled: enabled && project !== undefined && sorted.length > 0,
    queryFn: async ({ signal }) =>
      (
        await postApiFilesResolve({
          body: { paths: sorted, project: project ?? "", session },
          signal,
          throwOnError: true,
        })
      ).data,
    queryKey: ["files-resolve", session, project, sorted],
    staleTime: 60_000,
  });
}
