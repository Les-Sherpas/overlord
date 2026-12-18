import { snapshotQuery } from "@overlord/api/snapshot";
import { AGE_STEP_MS, useNowEvery } from "@overlord/core/now";
import { useQuery } from "@tanstack/react-query";
import { createFileRoute, useRouter } from "@tanstack/react-router";
import { QueryWait } from "@/components/organisms/RouteError";
import { NotesPage } from "@/features/notes/NotesPage";

/** `/notes`: the workspace's open notes and documents and what ended lately, read from the snapshot. */
export const Route = createFileRoute("/_authed/notes")({
  loaderDeps: ({ search }) => ({ project: search.project }),
  // Warmed, not awaited: the page draws its wait state at once and reads the same query.
  loader: ({ context, deps }) => {
    void context.queryClient.prefetchQuery(snapshotQuery(deps.project));
  },
  component: Notes,
});

function Notes() {
  const { project } = Route.useSearch();
  const router = useRouter();
  const now = useNowEvery(AGE_STEP_MS);
  const snapshot = useQuery(snapshotQuery(project));
  if (snapshot.data === undefined) {
    return <QueryWait query={snapshot} />;
  }
  return (
    <NotesPage
      hrefOf={(link) => router.buildLocation(link).href}
      now={now}
      open={(link) => void router.navigate(link)}
      project={project}
      snapshot={snapshot.data}
    />
  );
}
