import { messageOf } from "@overlord/api/errors";
import { messagesQuery } from "@overlord/api/messages";
import { snapshotQuery } from "@overlord/api/snapshot";
import { todosOn } from "@overlord/api/todos";
import { readVocab } from "@overlord/api/vocab";
import { AGE_STEP_MS, useNowEvery } from "@overlord/core/now";
import { viewSearch } from "@overlord/core/table/view";
import { type QueryClient, useQuery } from "@tanstack/react-query";
import { createFileRoute } from "@tanstack/react-router";
import { QueryWait } from "@/components/RouteError";
import { TodosOff } from "@/features/inbox/TodosOff";
import { MESSAGES_VIEW, MessagesPage } from "@/features/messages/MessagesPage";
import { useTableRoute } from "@/features/table/route";

/** Warm the snapshot, then, while Vigie is on, the messages: Vigie off, no todo is read, not even to warm the page. */
async function prefetchMessages(queryClient: QueryClient, project: string): Promise<void> {
  await queryClient.prefetchQuery(snapshotQuery(project));
  const snapshot = queryClient.getQueryData(snapshotQuery(project).queryKey);
  if (snapshot !== undefined && todosOn(snapshot)) {
    await queryClient.prefetchQuery(messagesQuery(project));
  }
}

/** The table's view in the URL, so a view is a link. */
export const Route = createFileRoute("/_authed/messages")({
  validateSearch: viewSearch,
  loaderDeps: ({ search }) => ({ project: search.project }),
  // Warmed, not awaited: the page draws its wait state at once and reads the same query.
  loader: ({ context, deps }) => {
    void prefetchMessages(context.queryClient, deps.project);
  },
  component: Messages,
});

/**
 * The Messages page over the todos the scouts found in the messaging sources; while Vigie, their only store, is off the
 * page reads nothing and says how to turn it on. The change stream's todo topic re-reads it.
 */
function Messages() {
  const { project, ...search } = Route.useSearch();
  const table = useTableRoute(search, MESSAGES_VIEW);
  const now = useNowEvery(AGE_STEP_MS);
  const snapshot = useQuery(snapshotQuery(project));
  const on = snapshot.data !== undefined && todosOn(snapshot.data);
  const messages = useQuery({ ...messagesQuery(project), enabled: on });
  if (snapshot.data === undefined) {
    return <QueryWait query={snapshot} />;
  }
  if (!on) {
    return (
      <TodosOff
        project={project}
        title="Messages"
        vigie={snapshot.data.vigie}
        vocab={readVocab(snapshot.data)}
      />
    );
  }
  if (messages.data === undefined && !messages.isError) {
    return <QueryWait query={messages} />;
  }
  return (
    <MessagesPage
      {...table}
      error={messages.isError ? messageOf(messages.error) : null}
      handled={messages.data?.closed ?? []}
      now={now}
      project={project}
      waiting={messages.data?.open ?? []}
      waitingTotal={messages.data?.openTotal ?? 0}
    />
  );
}
