import { browserQuery, useCloseBrowserTab } from "@overlord/api/browser/browser";
import { useQuery } from "@tanstack/react-query";
import { createFileRoute, useNavigate } from "@tanstack/react-router";
import { z } from "zod";
import { QueryWait } from "@/components/organisms/RouteError";
import { BrowserPage } from "@/features/browser/BrowserPage";
import { useDock } from "@/features/dock/DockProvider";

/** `/browser`: the server browser's tabs; `session` narrows them to the tabs one session drives. */
export const Route = createFileRoute("/_authed/browser")({
  validateSearch: z.object({ session: z.string().min(1).optional().catch(undefined) }),
  loader: ({ context }) => {
    void context.queryClient.prefetchQuery(browserQuery);
  },
  component: Browser,
});

/** The Browser page over the server browser's tabs, read again every couple of seconds. */
function Browser() {
  const { session } = Route.useSearch();
  const navigate = useNavigate();
  const { browsers } = useDock();
  const browser = useQuery(browserQuery);
  const close = useCloseBrowserTab();
  if (browser.data === undefined) {
    return <QueryWait query={browser} />;
  }
  return (
    <BrowserPage
      onClose={(tab) => close.mutate(tab.id)}
      onOpen={(tab) => browsers.open(tab.id, tab.title)}
      onShowAll={() =>
        void navigate({ search: (prev) => ({ ...prev, session: undefined }), to: "." })
      }
      session={session ?? null}
      state={browser.data}
    />
  );
}
