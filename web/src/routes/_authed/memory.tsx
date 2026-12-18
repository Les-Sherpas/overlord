import { snapshotQuery } from "@overlord/api/snapshot";
import {
  type MemoryFilter,
  memoryFilter,
  memorySearch,
  memorySearchOf,
} from "@overlord/core/memory/routeSearch";
import { useQuery } from "@tanstack/react-query";
import { createFileRoute, useNavigate, useRouter } from "@tanstack/react-router";
import { QueryWait } from "@/components/organisms/RouteError";
import { MemoryPage } from "@/features/memory/MemoryPage";

/** `/memory`: what the workspace `_authed`'s `project` names holds in its memory; the search and filters are in the URL. */
export const Route = createFileRoute("/_authed/memory")({
  validateSearch: memorySearch,
  loaderDeps: ({ search }) => ({ project: search.project }),
  loader: ({ context, deps }) => {
    void context.queryClient.prefetchQuery(snapshotQuery(deps.project));
  },
  component: Memory,
});

function Memory() {
  const { project, ...search } = Route.useSearch();
  const router = useRouter();
  const navigate = useNavigate();
  const snapshot = useQuery(snapshotQuery(project));
  if (snapshot.data === undefined) {
    return <QueryWait query={snapshot} />;
  }
  return (
    <MemoryPage
      filter={memoryFilter(search)}
      hrefOf={(link) => router.buildLocation(link).href}
      onFilter={(next: MemoryFilter) =>
        void navigate({ search: (prev) => ({ ...prev, ...memorySearchOf(next) }), to: "." })
      }
      open={(link) => void router.navigate(link)}
      project={project}
      vocab={snapshot.data.vocab}
    />
  );
}
