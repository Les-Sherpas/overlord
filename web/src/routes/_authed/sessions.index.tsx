import { viewSearch } from "@overlord/core/table/view";
import { createFileRoute, redirect } from "@tanstack/react-router";
import { z } from "zod";

/**
 * `/sessions`, the address the table had before it became `/tasks`: a link to it goes on there, its view (search,
 * filters, sort, grouping) and its open ticket's panel kept (`?ticket=` is now `?task=`).
 */
export const Route = createFileRoute("/_authed/sessions/")({
  validateSearch: viewSearch.extend({ ticket: z.string().optional().catch(undefined) }),
  beforeLoad: ({ search }) => {
    const { ticket, ...kept } = search;
    throw redirect({ replace: true, search: { ...kept, task: ticket }, to: "/tasks" });
  },
});
