import { processesQuery } from "@overlord/api/processes/query";
import { snapshotQuery } from "@overlord/api/snapshot";
import { useNowEvery } from "@overlord/core/now";
import { fallbacksOf } from "@overlord/core/processes/fallbacks";
import { viewSearch } from "@overlord/core/table/view";
import { useQuery } from "@tanstack/react-query";
import { createFileRoute } from "@tanstack/react-router";
import { QueryWait } from "@/components/organisms/RouteError";
import { PROCESSES_VIEW, ProcessesPage } from "@/features/processes/ProcessesPage";
import {
  useCancelProcess,
  useForceProcess,
  useRemoveQueuedProcess,
  useUntrackProcess,
} from "@/features/processes/verbs";
import { useTableRoute } from "@/features/table/route";

/** The table's view in the URL, so a view is a link. */
export const Route = createFileRoute("/_authed/processes")({
  validateSearch: viewSearch,
  loaderDeps: ({ search }) => ({ project: search.project }),
  // Warmed, not awaited: the page draws its wait state at once and reads the same query.
  loader: ({ context, deps }) => {
    void context.queryClient.prefetchQuery(processesQuery(deps.project));
  },
  component: Processes,
});

/** The Processes page over the queue, read every two seconds, its clock in seconds for the running ages. */
function Processes() {
  const { project, ...search } = Route.useSearch();
  const table = useTableRoute(search, PROCESSES_VIEW);
  const cancel = useCancelProcess(project);
  const force = useForceProcess(project);
  const removeQueued = useRemoveQueuedProcess(project);
  const untrack = useUntrackProcess(project);
  const now = useNowEvery(1000);
  const processes = useQuery(processesQuery(project));
  // The shell polls the snapshot; here it only says which of the sessions that asked are on the provider fallback.
  const snapshot = useQuery(snapshotQuery(project));
  if (processes.data === undefined) {
    return <QueryWait query={processes} />;
  }
  return (
    <ProcessesPage
      {...table}
      cancel={cancel}
      data={processes.data}
      fallbacks={fallbacksOf(snapshot.data)}
      force={force}
      now={now}
      project={project}
      removeQueued={removeQueued}
      untrack={untrack}
    />
  );
}
