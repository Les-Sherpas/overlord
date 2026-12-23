import { meQuery } from "@overlord/api/auth";
import { snapshotQuery } from "@overlord/api/snapshot";
import { AGE_STEP_MS, useNowEvery } from "@overlord/core/now";
import { viewSearch } from "@overlord/core/table/view";
import { useQuery } from "@tanstack/react-query";
import { createFileRoute, useNavigate } from "@tanstack/react-router";
import { z } from "zod";
import { QueryWait } from "@/components/organisms/RouteError";
import { readMode, type TasksMode, writeMode } from "@/features/sessions/graph/graphStore";
import { TICKETS_VIEW, TicketsPage } from "@/features/sessions/TicketsPage";
import { usePanelSearch } from "@/features/table/panelRoute";
import { useTableRoute } from "@/features/table/route";

/** The table's view and the open task's panel in the URL, so either is a link. */
export const Route = createFileRoute("/_authed/tasks")({
  validateSearch: viewSearch.extend({
    task: z.string().optional().catch(undefined),
    trace: z
      .string()
      .regex(/^(?:task|blockage):[A-Za-z0-9_-]+$/u)
      .max(128)
      .optional()
      .catch(undefined),
    view: z.enum(["table", "graph"]).optional().catch(undefined),
  }),
  loaderDeps: ({ search }) => ({ project: search.project }),
  // Warmed, not awaited: the page draws its wait state at once and reads the same query.
  loader: ({ context, deps }) => {
    void context.queryClient.prefetchQuery(snapshotQuery(deps.project));
  },
  component: Tasks,
});

/** The tasks' table over the snapshot the shell polls, under the key the actions invalidate. */
function Tasks() {
  const { project, trace, view: viewParam, ...search } = Route.useSearch();
  const navigate = useNavigate();
  const mode: TasksMode = viewParam ?? readMode(project) ?? "graph";
  const owner = useQuery(meQuery).data?.subject;
  const onMode = (next: TasksMode) => {
    writeMode(project, next);
    void navigate({
      replace: true,
      search: (prev) => ({ ...prev, view: next }),
      to: ".",
    });
  };
  const table = useTableRoute(search, TICKETS_VIEW);
  const panel = usePanelSearch("task");
  const now = useNowEvery(AGE_STEP_MS);
  const snapshot = useQuery(snapshotQuery(project));
  if (snapshot.data === undefined) {
    return <QueryWait query={snapshot} />;
  }
  return (
    <TicketsPage
      {...table}
      hrefOfTicket={panel.hrefOf}
      atlas={
        owner === undefined
          ? undefined
          : {
              owner,
              trace,
              onTrace: (next) => {
                void navigate({
                  replace: true,
                  search: (prev) => ({ ...prev, trace: next, view: mode }),
                  to: ".",
                });
              },
            }
      }
      mode={mode}
      onMode={onMode}
      now={now}
      project={project}
      readAt={snapshot.dataUpdatedAt}
      show={panel.show}
      shown={panel.shown}
      snapshot={snapshot.data}
    />
  );
}
