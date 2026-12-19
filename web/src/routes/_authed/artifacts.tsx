import { artifactsQuery } from "@overlord/api/artifacts/api";
import { messageOf } from "@overlord/api/errors";
import { snapshotQuery } from "@overlord/api/snapshot";
import { entryOf } from "@overlord/core/artifacts/entries";
import { AGE_STEP_MS, useNowEvery } from "@overlord/core/now";
import { viewSearch } from "@overlord/core/table/view";
import { useQuery } from "@tanstack/react-query";
import { createFileRoute, useRouter } from "@tanstack/react-router";
import { useMemo } from "react";
import { QueryWait } from "@/components/organisms/RouteError";
import { ARTIFACTS_VIEW, ArtifactsPage } from "@/features/artifacts/ArtifactsPage";
import { useTableRoute } from "@/features/table/route";

/** The table's view in the URL, so it is a link; the open artifact is the dock's `artifact` param. */
export const Route = createFileRoute("/_authed/artifacts")({
  validateSearch: viewSearch,
  loaderDeps: ({ search }) => ({ project: search.project }),
  // Warmed, not awaited: the page draws its wait state at once and reads the same queries.
  loader: ({ context, deps }) => {
    void context.queryClient.prefetchQuery(snapshotQuery(deps.project));
    void context.queryClient.prefetchQuery(artifactsQuery(deps.project));
  },
  component: Artifacts,
});

/** The Artifacts page over the workspace's artifact list (newest first) and the snapshot's project titles. */
function Artifacts() {
  const { project, ...search } = Route.useSearch();
  const router = useRouter();
  const table = useTableRoute(search, ARTIFACTS_VIEW);
  const now = useNowEvery(AGE_STEP_MS);
  const snapshot = useQuery(snapshotQuery(project));
  const list = useQuery(artifactsQuery(project));
  const entries = useMemo(() => (list.data ?? []).map(entryOf), [list.data]);
  if (snapshot.data === undefined) {
    return <QueryWait query={snapshot} />;
  }
  return (
    <ArtifactsPage
      {...table}
      artifactHref={(id) =>
        router.buildLocation({ search: (prev) => ({ ...prev, artifact: id }), to: "." }).href
      }
      entries={entries}
      error={list.isError ? messageOf(list.error) : null}
      now={now}
      project={project}
      retry={() => void list.refetch()}
      snapshot={snapshot.data}
    />
  );
}
