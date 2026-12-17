import { actionsDueQuery } from "@overlord/api/actions/query";
import { snapshotQuery } from "@overlord/api/snapshot";
import { AGE_STEP_MS, useNowEvery } from "@overlord/core/now";
import { viewSearch } from "@overlord/core/table/view";
import { useQuery } from "@tanstack/react-query";
import { createFileRoute } from "@tanstack/react-router";
import { QueryWait } from "@/components/RouteError";
import { ACTIONS_VIEW, ActionsPage } from "@/features/actions/ActionsPage";
import { useTableRoute } from "@/features/table/route";

/** The table's view in the URL, so a view is a link. */
export const Route = createFileRoute("/_authed/actions")({
  validateSearch: viewSearch,
  loaderDeps: ({ search }) => ({ project: search.project }),
  // Warmed, not awaited: the page draws what the snapshot holds at once and the GitHub part when it lands.
  loader: ({ context, deps }) => {
    void context.queryClient.prefetchQuery(actionsDueQuery(deps.project));
  },
  component: Actions,
});

/**
 * The Actions page over the snapshot (pins, sessions' questions) and overlordd's last read of GitHub and a-toi.md; the
 * change stream re-reads each when it changed.
 */
function Actions() {
  const { project, ...search } = Route.useSearch();
  const table = useTableRoute(search, ACTIONS_VIEW);
  const now = useNowEvery(AGE_STEP_MS);
  const snapshot = useQuery(snapshotQuery(project));
  const due = useQuery(actionsDueQuery(project));
  if (snapshot.data === undefined) {
    return <QueryWait query={snapshot} />;
  }
  const panel = snapshot.data;
  return (
    <ActionsPage
      {...table}
      asks={panel.asks}
      due={due.data}
      now={now}
      pins={panel.status?.pins ?? []}
      project={project}
    />
  );
}
