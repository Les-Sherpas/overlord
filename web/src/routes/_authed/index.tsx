import { prefetchHome } from "@overlord/api/home/prefetch";
import { sessionsQuery } from "@overlord/api/shell/query";
import { NO_VOCAB } from "@overlord/api/vocab";
import { viewSearch } from "@overlord/core/table/view";
import { vocabQuery, word } from "@overlord/core/vocab";
import { useQuery } from "@tanstack/react-query";
import { createFileRoute, Link, redirect } from "@tanstack/react-router";
import { z } from "zod";
import { PageHeader } from "@/components/page/PageHeader";
import { QueryWait } from "@/components/RouteError";
import { useIsMobile } from "@/components/ui/use-mobile";
import { SessionChat } from "@/features/chat/SessionChat";
import { NeedsYou } from "@/features/home/NeedsYou";

/** What a Tickets link carried while it was `/`: a saved view, or Show done. */
const tasksSearch = viewSearch.extend({ done: z.literal(1).optional().catch(undefined) });

/**
 * `/`, Overlord's home: the chat with the workspace's main session, whoever it is now. The Brief and any file are the
 * right dock's (`features/dock`), on every page. A link from when `/` was the Tickets page (a view or Show done in its
 * query) goes on to the Tasks page, its search kept and its filters, sort and grouping dropped: they named the old
 * table's columns.
 */
export const Route = createFileRoute("/_authed/")({
  validateSearch: tasksSearch,
  beforeLoad: ({ search }) => {
    // Only a Tickets view's own keys: the dock's (`file`, `line`, `artifact`, from `/_authed`) go on with the rest.
    const view = Object.keys(tasksSearch.shape).filter((key) => key !== "project");
    if (view.some((key) => Reflect.get(search, key) !== undefined)) {
      const { done: _done, f: _f, group: _group, sort: _sort, ...kept } = search;
      throw redirect({ replace: true, search: kept, to: "/tasks" });
    }
  },
  loaderDeps: ({ search }) => ({ project: search.project }),
  // Warmed, not awaited: the page draws its wait state at once and reads the same queries.
  // The Brief's snapshot is the shell's poll, which runs only for a workspace overlordd records.
  loader: ({ context, deps }) => {
    void prefetchHome(context.queryClient, deps.project);
  },
  component: Home,
});

function Home() {
  const { project } = Route.useSearch();
  const sessions = useQuery(sessionsQuery(project));
  const main = sessions.data?.find((s) => s.main);
  // A phone's Brief is a sheet out of sight: what blocks the owner sits over the composer instead, under the thumb.
  const phone = useIsMobile();
  return (
    <div className="h-full min-w-0">
      {sessions.data === undefined ? (
        <QueryWait query={sessions} />
      ) : main === undefined ? (
        <NoMain project={project} />
      ) : (
        <SessionChat
          needs={phone ? <NeedsYou folded project={project} /> : undefined}
          project={project}
          session={main.session}
        />
      )}
    </div>
  );
}

/** The home of a workspace with no main session yet. */
function NoMain({ project }: { readonly project: string }) {
  const words = useQuery(vocabQuery(project)).data ?? NO_VOCAB;
  return (
    <section className="flex flex-col gap-4">
      <PageHeader title={`No ${word(words, "main-session")} yet`} />
      <p className="text-sm text-muted-foreground">
        No {word(words, "session")} holds that role in this {word(words, "workspace")} yet.{" "}
        <Link className="underline underline-offset-2" search={{ project }} to="/tasks">
          Open {word(words, "ticket", { many: true, sentence: true })}
        </Link>
      </p>
      <NeedsYou project={project} />
    </section>
  );
}
