import { snapshotQuery } from "@overlord/api/snapshot";
import { AGE_STEP_MS, useNowEvery } from "@overlord/core/now";
import { viewSearch } from "@overlord/core/table/view";
import { useQuery } from "@tanstack/react-query";
import { createFileRoute } from "@tanstack/react-router";
import { QueryWait } from "@/components/organisms/RouteError";
import { ROLES_VIEW, RolesPage } from "@/features/roles/RolesPage";
import { useTableRoute } from "@/features/table/route";

/** The table's view in the URL, so a view is a link. */
export const Route = createFileRoute("/_authed/roles")({
  validateSearch: viewSearch,
  loaderDeps: ({ search }) => ({ project: search.project }),
  // Warmed, not awaited: the page draws its wait state at once and reads the same query.
  loader: ({ context, deps }) => {
    void context.queryClient.prefetchQuery(snapshotQuery(deps.project));
  },
  component: Roles,
});

/** The Roles & jobs page over the snapshot the shell polls. */
function Roles() {
  const { project, ...search } = Route.useSearch();
  const table = useTableRoute(search, ROLES_VIEW);
  const now = useNowEvery(AGE_STEP_MS);
  const snapshot = useQuery(snapshotQuery(project));
  if (snapshot.data === undefined) {
    return <QueryWait query={snapshot} />;
  }
  return <RolesPage {...table} now={now} project={project} snapshot={snapshot.data} />;
}
