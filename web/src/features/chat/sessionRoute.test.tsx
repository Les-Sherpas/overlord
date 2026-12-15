import { sessionStatusQuery } from "@overlord/api/chat/query";
import type { SessionStatus } from "@overlord/api/client/types.gen";
import { serve } from "@overlord/api/testing/fakeOverlordd";
import { QueryClient } from "@tanstack/react-query";
import { waitFor } from "@testing-library/react";
import { expect, it } from "vitest";
import { Route } from "@/routes/_authed/sessions.$name";

const status: SessionStatus = {
  asks: [],
  compacting: false,
  context: null,
  main: false,
  profile: null,
  ready: true,
  running: true,
  session: "ann",
  session_file: null,
  workspace: "/p",
  working: false,
};

it("warms the session's status from the route's loader, under the key the chat reads", async () => {
  const calls = serve({
    "GET /api/sessions/:id/status": () => status,
  });
  const queryClient = new QueryClient();
  const options = Route.options as unknown as {
    readonly loaderDeps: (match: { search: { project: string } }) => { project: string };
    readonly loader: (match: {
      context: { queryClient: QueryClient };
      deps: { project: string };
      params: { name: string };
    }) => void;
  };
  const deps = options.loaderDeps({ search: { project: "/p" } });
  options.loader({ context: { queryClient }, deps, params: { name: "ann" } });
  await waitFor(() =>
    expect(queryClient.getQueryData(sessionStatusQuery("ann", "/p").queryKey)).toEqual(status),
  );
  expect(calls.map((c) => c.path)).toEqual(["/api/sessions/ann/status"]);
});
