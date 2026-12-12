import { workspacesQuery } from "@overlord/api/shell/query";
import { snapshotQuery } from "@overlord/api/snapshot";
import { NO_VOCAB } from "@overlord/api/vocab";
import { titleOf } from "@overlord/core/title";
import { type QueryClient, useQuery } from "@tanstack/react-query";
import { createRootRouteWithContext, Outlet, useLocation, useSearch } from "@tanstack/react-router";
import { useEffect, useRef } from "react";
import { env } from "@/env";

type RouterContext = { readonly queryClient: QueryClient };

/** How long after a navigation a heading that appears late (a page drawn from data) still takes focus. */
const SETTLE_MS = 3_000;

export const Route = createRootRouteWithContext<RouterContext>()({
  component: Root,
});

function Root() {
  const { pathname } = useLocation();
  const { project = env.VITE_OVERLORD_PROJECT } = useSearch({ strict: false });
  // The shell reads the workspaces; this only follows its answer, never asks itself (a signed-out page would 401).
  const workspaces = useQuery({ ...workspacesQuery, enabled: false });
  const workspace = workspaces.data?.find((w) => w.key === project);
  const label = workspace === undefined ? null : (workspace.name ?? workspace.key);
  // The page names use the workspace's words, read from the snapshot the shell polls.
  const vocab = useQuery({
    ...snapshotQuery(project),
    enabled: false,
    select: (snapshot) => snapshot.vocab,
  }).data;
  const last = useRef(pathname);
  const mainRef = useRef<HTMLDivElement>(null);
  useEffect(() => {
    // The first paint keeps the browser's own focus; every navigation after it moves to the page's heading, so a
    // keyboard or screen-reader user starts at the top of what they asked for rather than on the link they left.
    // Compared with the last path rather than flagged on mount: StrictMode's replayed Effect sees the same path.
    if (last.current === pathname) {
      return;
    }
    last.current = pathname;
    const main = mainRef.current;
    if (main === null) {
      return;
    }
    // The page's heading: never one inside the transcript (`role="log"`), which is a message's markdown. The route
    // may still be drawing the page it left, or a page drawn from data shows its heading late, so the focus is placed
    // again whenever the heading it holds is replaced, until the page settles or the owner moves focus themselves.
    let held: HTMLElement | null = null;
    const place = (): void => {
      const active = document.activeElement;
      const free = active === null || active === document.body || active === held;
      if (!free && held !== null) {
        return;
      }
      const heading = [...main.querySelectorAll("h1")].find(
        (h) => h.closest('[role="log"]') === null,
      );
      if (heading === undefined || heading === held) {
        return;
      }
      heading.setAttribute("tabindex", "-1");
      heading.focus({ preventScroll: true });
      held = heading;
    };
    place();
    const watch = new MutationObserver(place);
    watch.observe(main, { childList: true, subtree: true });
    const stop = window.setTimeout(() => watch.disconnect(), SETTLE_MS);
    return () => {
      watch.disconnect();
      window.clearTimeout(stop);
    };
  }, [pathname]);
  return (
    <div className="min-h-svh" ref={mainRef}>
      <title>{titleOf(pathname, label, vocab ?? NO_VOCAB)}</title>
      <Outlet />
    </div>
  );
}
