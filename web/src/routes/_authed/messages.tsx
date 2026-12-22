import { messageOf } from "@overlord/api/errors";
import { prefetchInbox } from "@overlord/api/inbox/prefetch";
import { snapshotQuery } from "@overlord/api/snapshot";
import { inboxQuery, TODOS_PAGE, todosOn } from "@overlord/api/todos";
import { currentInboxSearch, inboxSearch } from "@overlord/core/inbox/routeSearch";
import { INBOX_VIEW } from "@overlord/core/inbox/view";
import { AGE_STEP_MS, useNowEvery } from "@overlord/core/now";
import { readView, type View, writeView } from "@overlord/core/table/view";
import { useQuery } from "@tanstack/react-query";
import { createFileRoute, redirect, useNavigate } from "@tanstack/react-router";
import { QueryWait } from "@/components/organisms/RouteError";
import { InboxPage } from "@/features/inbox/InboxPage";
import { TodosOff } from "@/features/inbox/TodosOff";
import { usePanelSearch } from "@/features/table/panelRoute";
import { useTableRoute } from "@/features/table/route";

/**
 * The Messages page (the user's todos, the scouted inbound messages among them): the table's view, its page and its
 * page size, in the URL so a filtered page is a bookmark; an old link goes on with what replaced what it carries
 * (`currentInboxSearch`: an old Messages page link with the Needs reply filter, `/inbox` comes here as it is).
 */
export const Route = createFileRoute("/_authed/messages")({
  validateSearch: inboxSearch,
  beforeLoad: ({ search }) => {
    const current = currentInboxSearch(search);
    if (current !== null) {
      throw redirect({ replace: true, search: current, to: "/messages" });
    }
  },
  loaderDeps: ({ search }) => ({
    page: search.page ?? 1,
    project: search.project,
    size: search.size ?? TODOS_PAGE,
    view: readView(search, INBOX_VIEW),
  }),
  // Warmed, not awaited: the page draws its wait state at once and reads the same queries.
  loader: ({ context, deps }) => {
    void prefetchInbox(context.queryClient, deps);
  },
  component: Messages,
});

/**
 * The Messages page of the view's request the URL names, answered by overlordd from Vigie (the page draws what it
 * gets, never the workspace's list), and the snapshot (pins, linked tickets, the words), both polled by the shell. A
 * failed read of the todos shows on the page, beside the snapshot's parts it still draws. A view change goes back to
 * the first page; a page change closes an open todo, whose row it takes off the screen. While Vigie is off the page
 * reads no todo and says how to turn them on.
 */
function Messages() {
  const { project, page = 1, size = TODOS_PAGE, ...search } = Route.useSearch();
  const navigate = useNavigate();
  const panel = usePanelSearch("todo");
  const table = useTableRoute(search, INBOX_VIEW);
  const now = useNowEvery(AGE_STEP_MS);
  const snapshot = useQuery(snapshotQuery(project));
  const on = snapshot.data !== undefined && todosOn(snapshot.data);
  const answer = useQuery({ ...inboxQuery(project, table.view, page, size), enabled: on });
  if (snapshot.data === undefined) {
    return <QueryWait query={snapshot} />;
  }
  if (!on) {
    return (
      <TodosOff
        hrefOf={table.hrefOf}
        open={table.open}
        project={project}
        vigie={snapshot.data.vigie}
        vocab={snapshot.data.vocab}
      />
    );
  }
  return (
    <InboxPage
      {...table}
      now={now}
      onView={(view: View) =>
        void navigate({
          replace: true,
          search: (prev) => ({ ...prev, ...writeView(view, INBOX_VIEW), page: undefined }),
          to: ".",
        })
      }
      panel={panel}
      project={project}
      snapshot={snapshot.data}
      todos={{
        counts: answer.data?.counts,
        error: answer.isError ? messageOf(answer.error) : null,
        paging: {
          loading: answer.isPending || answer.isPlaceholderData,
          onPage: (to) =>
            void navigate({
              search: (prev) => ({ ...prev, page: to === 1 ? undefined : to, todo: undefined }),
              to: ".",
            }),
          onSize: (to) =>
            void navigate({
              replace: true,
              search: (prev) => ({
                ...prev,
                page: undefined,
                size: to === TODOS_PAGE ? undefined : to,
                todo: undefined,
              }),
              to: ".",
            }),
          page,
          size,
        },
        rows: answer.data?.items ?? [],
        total: answer.data?.total ?? 0,
      }}
    />
  );
}
