import { sessionStatusQuery } from "@overlord/api/chat/query";
import { createFileRoute } from "@tanstack/react-router";
import { SessionChat } from "@/features/chat/SessionChat";

/**
 * `/sessions/$name`: the chat with one session. The loader starts the session's status read, the one the chat waits on
 * before it opens the stream, so a link hovered or focused finds it under way; the shell already polls the snapshot.
 */
export const Route = createFileRoute("/_authed/sessions/$name")({
  loaderDeps: ({ search }) => ({ project: search.project }),
  loader: ({ context, deps, params }) => {
    void context.queryClient.prefetchQuery(sessionStatusQuery(params.name, deps.project));
  },
  component: Chat,
});

function Chat() {
  const { name } = Route.useParams();
  const { project } = Route.useSearch();
  return <SessionChat project={project} session={name} />;
}
