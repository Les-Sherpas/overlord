import { createFileRoute } from "@tanstack/react-router";
import { SetupPage } from "@/features/setup/SetupPage";

/** `/setup`: the one-form setup of the workspace `_authed`'s `project` names. */
export const Route = createFileRoute("/_authed/setup")({
  component: Setup,
});

function Setup() {
  const { project } = Route.useSearch();
  return <SetupPage search={{ project }} />;
}
