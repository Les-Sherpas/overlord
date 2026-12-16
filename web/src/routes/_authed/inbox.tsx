import { inboxSearch } from "@overlord/core/inbox/routeSearch";
import { createFileRoute, redirect } from "@tanstack/react-router";

/**
 * `/inbox`, the address the todos had before they became the Messages page: a link to it goes on there, its view,
 * page, page size and open todo kept.
 */
export const Route = createFileRoute("/_authed/inbox")({
  validateSearch: inboxSearch,
  beforeLoad: ({ search }) => {
    throw redirect({ replace: true, search, to: "/messages" });
  },
});
