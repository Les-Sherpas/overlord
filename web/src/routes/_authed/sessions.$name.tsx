import { createFileRoute } from "@tanstack/react-router";
import { SessionChat } from "@/features/chat/SessionChat";

export const Route = createFileRoute("/_authed/sessions/$name")({
  component: Chat,
});

function Chat() {
  const { name } = Route.useParams();
  const { project } = Route.useSearch();
  return <SessionChat project={project} session={name} />;
}
