import { meQuery, SessionGone } from "@overlord/api/auth";
import { workspacesQuery } from "@overlord/api/shell/query";
import { dockSearch } from "@overlord/core/dock/search";
import { lastProject, rememberProject } from "@overlord/core/lastProject";
import { pageSearch } from "@overlord/core/settings/sections";
import { useQuery } from "@tanstack/react-query";
import {
  createFileRoute,
  Navigate,
  Outlet,
  redirect,
  useLocation,
  useMatch,
} from "@tanstack/react-router";
import { useEffect } from "react";
import { z } from "zod";
import { env } from "@/env";
import { Shell } from "@/features/shell/Shell";
import { AuthedError } from "@/features/shell/Unreachable";
import { browserStore } from "@/lib/storage";

/** This browser's localStorage, where the last workspace opened is kept. */

/**
 * Every page but the two auth pages: a session first, and the project the page reads as a typed search param. A link
 * from when the settings were a modal over any page (`settings`, the section, `""` the start; `sq`, its search) goes to
 * the settings page at that section. `file`, `line` and `artifact` are the right dock's: any page can carry them.
 */
export const Route = createFileRoute("/_authed")({
  validateSearch: z.object({
    project: z.string().default(() => lastProject(browserStore, env.VITE_OVERLORD_PROJECT)),
    settings: z.string().optional().catch(undefined),
    sq: z.string().optional().catch(undefined),
    ...dockSearch.shape,
  }),
  beforeLoad: async ({ context, location, search }) => {
    try {
      await context.queryClient.ensureQueryData(meQuery);
    } catch (thrown) {
      if (thrown instanceof SessionGone) {
        throw redirect({ search: { redirect: location.href }, to: "/login" });
      }
      throw thrown;
    }
    if (search.settings !== undefined) {
      throw redirect({
        replace: true,
        search: { project: search.project, ...pageSearch(search.settings, search.sq) },
        to: "/settings",
      });
    }
  },
  // Warmed beside the page's own loader rather than once the shell draws, and not awaited: a page change never waits on
  // it. A failed read is the shell's to show.
  loader: ({ context }) => {
    void context.queryClient.prefetchQuery(workspacesQuery);
  },
  component: Authed,
  errorComponent: AuthedError,
});

/**
 * Every page inside the shell (its header, or the empty state for a project with no workspace). A session that ends while
 * a page is open (any 401 invalidates `me`) sends the browser back to `/login`.
 */
function Authed() {
  const session = useQuery(meQuery);
  const location = useLocation();
  const { project } = Route.useSearch();
  const workspaces = useQuery(workspacesQuery);
  const known = workspaces.data?.some((w) => w.key === project) === true;
  useEffect(() => {
    if (known) {
      rememberProject(browserStore, project);
    }
  }, [known, project]);
  // The setup funnel is the page for a project with no workspace, so the shell draws it rather than the empty state.
  const setup = useMatch({ from: "/_authed/setup", shouldThrow: false }) !== undefined;
  if (session.error instanceof SessionGone) {
    return <Navigate search={{ redirect: location.href }} to="/login" />;
  }
  return (
    <Shell project={project} setup={setup}>
      <Outlet />
    </Shell>
  );
}
