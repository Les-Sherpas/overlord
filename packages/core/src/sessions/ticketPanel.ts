import { artifactsQuery } from "@overlord/api/artifacts/api";
import { useQuery } from "@tanstack/react-query";

/** The ticket `slug`'s artifacts, newest first; undefined until read, and never read while `enabled` is false. */
export function useTicketArtifacts(project: string, slug: string, enabled: boolean) {
  return useQuery({ ...artifactsQuery(project, { slug }), enabled }).data;
}
