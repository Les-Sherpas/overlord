/**
 * `/` is the main session's chat now, and the tickets live on the Sessions panel: the old addresses still land where
 * they meant, through the real route tree in a memory router. The `-` prefix keeps this file out of the route tree.
 */

import type * as AuthModule from "@overlord/api/auth";
import { notFound, serve } from "@overlord/api/testing/fakeOverlordd";
import { QueryClient, QueryClientProvider, queryOptions } from "@tanstack/react-query";
import {
  type AnyRouter,
  createMemoryHistory,
  createRouter,
  RouterProvider,
} from "@tanstack/react-router";
import { render } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { routeTree } from "@/routeTree.gen";

vi.mock("@overlord/api/auth", async (original) => {
  const real = await original<typeof AuthModule>();
  return {
    ...real,
    meQuery: queryOptions({
      queryFn: () => ({ csrf: "c", subject: "owner" }),
      queryKey: ["me-stub"],
      retry: false,
    }),
  };
});

// The redirects need none of what the pages they land on ask for.
beforeEach(() => {
  serve({
    "GET /api/sessions": notFound,
    "GET /api/snapshot": notFound,
    "GET /api/todos": notFound,
    "GET /api/upgrade": notFound,
    "GET /api/workspaces": notFound,
  });
});

/** The router once it settled on `path`, redirects followed, its page drawn. */
async function openAt(path: string): Promise<AnyRouter> {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const router = createRouter({
    context: { queryClient },
    history: createMemoryHistory({ initialEntries: [path] }),
    routeTree,
  });
  await router.load();
  render(
    <QueryClientProvider client={queryClient}>
      <RouterProvider router={router} />
    </QueryClientProvider>,
  );
  return router;
}

describe("the home and the old addresses", () => {
  it("a Tickets view saved while it was `/` opens the Tasks page, its search and workspace kept", async () => {
    const router = await openAt("/?project=%2Fp&q=wire&f=lane%3Atodo&done=1");
    expect(router.state.location.pathname).toBe("/tasks");
    expect(router.state.location.search).toEqual({ project: "/p", q: "wire" });
  });

  it("a legacy /inbox link with Show closed opens with no band filter", async () => {
    const router = await openAt("/inbox?project=%2Fp&closed=1");
    expect(router.state.location.pathname).toBe("/messages");
    expect(router.state.location.search).toEqual({ f: "", project: "/p" });
  });

  it("an old Messages page link opens the Needs reply filter, its words kept", async () => {
    const router = await openAt("/messages?project=%2Fp&q=refund&f=state%3Aanswer");
    expect(router.state.location.pathname).toBe("/messages");
    expect(router.state.location.search).toEqual({
      f: "band:needs,hand,later;source:slack,gmail-work,gmail-perso,whatsapp,imessage",
      group: "reply",
      project: "/p",
      q: "refund",
      sort: "-age",
    });
  });

  it("a legacy /inbox link filtering on `investigating` filters on `in_progress`, its other values kept", async () => {
    const router = await openAt("/inbox?project=%2Fp&f=state%3Anew%2Cinvestigating%3Blevel%3AHIGH");
    expect(router.state.location.pathname).toBe("/messages");
    expect(router.state.location.search).toEqual({
      f: "state:new,in_progress;level:HIGH",
      project: "/p",
    });
  });

  it("a plain `/` stays home", async () => {
    const router = await openAt("/?project=%2Fp");
    expect(router.state.location.pathname).toBe("/");
  });
});
