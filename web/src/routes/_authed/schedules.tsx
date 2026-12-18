import { messageOf } from "@overlord/api/errors";
import { schedulesQuery } from "@overlord/api/schedules";
import { snapshotQuery } from "@overlord/api/snapshot";
import { AGE_STEP_MS, useNowEvery } from "@overlord/core/now";
import { viewSearch } from "@overlord/core/table/view";
import { useQuery } from "@tanstack/react-query";
import { createFileRoute } from "@tanstack/react-router";
import { z } from "zod";
import { QueryWait } from "@/components/organisms/RouteError";
import { SCHEDULES_VIEW, SchedulesPage } from "@/features/schedules/SchedulesPage";
import { usePanelSearch } from "@/features/table/panelRoute";
import { useTableRoute } from "@/features/table/route";

/** The table's view and the open row's panel in the URL, so either is a link. */
export const Route = createFileRoute("/_authed/schedules")({
  validateSearch: viewSearch.extend({ schedule: z.string().optional().catch(undefined) }),
  loaderDeps: ({ search }) => ({ project: search.project }),
  // Warmed, not awaited: the page draws its wait state at once and reads the same queries.
  loader: ({ context, deps }) => {
    void context.queryClient.prefetchQuery(snapshotQuery(deps.project));
    void context.queryClient.prefetchQuery(schedulesQuery(deps.project));
  },
  component: Schedules,
});

/** The Schedules page over the snapshot the shell polls (the system rows) and the user's schedules. */
function Schedules() {
  const { project, ...search } = Route.useSearch();
  const table = useTableRoute(search, SCHEDULES_VIEW);
  const panel = usePanelSearch("schedule");
  const now = useNowEvery(AGE_STEP_MS);
  const snapshot = useQuery(snapshotQuery(project));
  const mine = useQuery(schedulesQuery(project));
  if (snapshot.data === undefined) {
    return <QueryWait query={snapshot} />;
  }
  return (
    <SchedulesPage
      {...table}
      mine={{
        error: mine.isError ? messageOf(mine.error) : null,
        retry: () => void mine.refetch(),
        roles: mine.data?.roles ?? [],
        schedules: mine.data?.schedules ?? [],
      }}
      now={now}
      panel={panel}
      project={project}
      snapshot={snapshot.data}
    />
  );
}
