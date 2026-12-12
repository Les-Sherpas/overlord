import { snapshotQuery } from "@overlord/api/snapshot";
import { AGE_STEP_MS, useNowEvery } from "@overlord/core/now";
import { viewSearch } from "@overlord/core/table/view";
import { useQuery } from "@tanstack/react-query";
import { createFileRoute } from "@tanstack/react-router";
import { z } from "zod";
import { QueryWait } from "@/components/RouteError";
import { SESSIONS_VIEW, SessionsPage } from "@/features/sessions/SessionsPage";
import { usePanelSearch } from "@/features/table/panelRoute";
import { useTableRoute } from "@/features/table/route";

/** The table's view and the open task's panel in the URL, so either is a link. */
export const Route = createFileRoute("/_authed/tasks")({
  validateSearch: viewSearch.extend({ task: z.string().optional().catch(undefined) }),
  loaderDeps: ({ search }) => ({ project: search.project }),
  // Warmed, not awaited: the page draws its wait state at once and reads the same query.
  loader: ({ context, deps }) => {
    void context.queryClient.prefetchQuery(snapshotQuery(deps.project));
  },
  component: Tasks,
});

/** The tasks' table over the snapshot the shell polls, under the key the actions invalidate. */
function Tasks() {
  const { project, ...search } = Route.useSearch();
  const table = useTableRoute(search, SESSIONS_VIEW);
  const panel = usePanelSearch("task");
  const now = useNowEvery(AGE_STEP_MS);
  const snapshot = useQuery(snapshotQuery(project));
  if (snapshot.data === undefined) {
    return <QueryWait query={snapshot} />;
  }
  return (
    <SessionsPage
      {...table}
      hrefOfTicket={panel.hrefOf}
      now={now}
      project={project}
      show={panel.show}
      shown={panel.shown}
      snapshot={snapshot.data}
    />
  );
}
