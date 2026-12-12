import { snapshotQuery } from "@overlord/api/snapshot";
import { useQuery } from "@tanstack/react-query";
import { createFileRoute, useRouter } from "@tanstack/react-router";
import { QueryWait } from "@/components/RouteError";
import { MemoryPage } from "@/features/memory/MemoryPage";

/** `/memory`: what the workspace `_authed`'s `project` names holds in its memory. */
export const Route = createFileRoute("/_authed/memory")({
  loaderDeps: ({ search }) => ({ project: search.project }),
  loader: ({ context, deps }) => {
    void context.queryClient.prefetchQuery(snapshotQuery(deps.project));
  },
  component: Memory,
});

function Memory() {
  const { project } = Route.useSearch();
  const router = useRouter();
  const snapshot = useQuery(snapshotQuery(project));
  if (snapshot.data === undefined) {
    return <QueryWait query={snapshot} />;
  }
  return (
    <MemoryPage
      hrefOf={(link) => router.buildLocation(link).href}
      open={(link) => void router.navigate(link)}
      project={project}
      vocab={snapshot.data.vocab}
    />
  );
}
